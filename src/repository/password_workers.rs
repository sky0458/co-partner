//! Password hashing uses two fixed, reusable OS threads. A Tokio blocking pool
//! caps simultaneous calls with a semaphore, but successive 19 MiB Argon2id
//! allocations can still land in many unrelated allocator arenas. Neither
//! password cost nor the number of concurrent verifications is reduced here.
use std::sync::{mpsc, Arc};
use tokio::sync::{oneshot, Semaphore};

type Job = Box<dyn FnOnce() + Send + 'static>;
struct Worker {
    permit: Arc<Semaphore>,
    submit: mpsc::SyncSender<Job>,
}
pub(super) struct PasswordWorkers(Vec<Worker>);

impl PasswordWorkers {
    pub(super) fn new() -> std::io::Result<Self> {
        let mut workers = Vec::with_capacity(2);
        for n in 0..2 {
            let (submit, receiver) = mpsc::sync_channel::<Job>(1);
            std::thread::Builder::new()
                .name(format!("cp-password-{n}"))
                .spawn(move || {
                    while let Ok(job) = receiver.recv() {
                        // A failed job drops its permit and reply. Unexpected panics
                        // cannot strand a slot or terminate this worker.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    }
                })?;
            workers.push(Worker {
                permit: Arc::new(Semaphore::new(1)),
                submit,
            });
        }
        Ok(Self(workers))
    }
    pub(super) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, ()> {
        // Prefer the first idle worker: serial logins reuse the same arena.
        // No caller waits in an unbounded queue, and no async thread blocks.
        let (worker, permit) = self
            .0
            .iter()
            .find_map(|w| Some((w, w.permit.clone().try_acquire_owned().ok()?)))
            .ok_or(())?;
        let (result, receive) = oneshot::channel();
        worker
            .submit
            .try_send(Box::new(move || {
                if result.is_closed() {
                    return;
                }
                let value =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|_| ());
                // A running job owns the slot even if the caller cancels. Its
                // Zeroizing inputs have been dropped before admitting another job.
                drop(permit);
                let _ = result.send(value);
            }))
            .map_err(|_| ())?;
        receive.await.map_err(|_| ())?
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn serial_reuses_one_worker_and_panicking_work_does_not_poison_it() {
        let pool = PasswordWorkers::new().unwrap();
        let id = pool.run(|| std::thread::current().id()).await.unwrap();
        for _ in 0..6 {
            assert_eq!(pool.run(|| std::thread::current().id()).await.unwrap(), id);
        }
        assert!(pool.run::<()>(|| panic!("test failure")).await.is_err());
        assert_eq!(pool.run(|| std::thread::current().id()).await.unwrap(), id);
    }
    #[tokio::test]
    async fn two_workers_are_independent_and_cancellation_does_not_open_a_third_slot() {
        let pool = Arc::new(PasswordWorkers::new().unwrap());
        let start = |p: Arc<PasswordWorkers>| {
            let (started, observed) = oneshot::channel();
            let (finish, wait) = mpsc::channel();
            let task = tokio::spawn(async move {
                p.run(move || {
                    let _ = started.send(std::thread::current().id());
                    wait.recv().unwrap();
                })
                .await
            });
            (task, observed, finish)
        };
        let (a, first, end_a) = start(pool.clone());
        let a_id = first.await.unwrap();
        let (b, second, end_b) = start(pool.clone());
        assert_ne!(a_id, second.await.unwrap());
        assert!(pool.run(|| ()).await.is_err());
        a.abort();
        assert!(a.await.unwrap_err().is_cancelled());
        assert!(pool.run(|| ()).await.is_err());
        end_b.send(()).unwrap();
        assert!(b.await.unwrap().is_ok());
        assert!(pool.run(|| ()).await.is_ok());
        end_a.send(()).unwrap();
    }
}
