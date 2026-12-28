//! A single lease reaper for either transport.
use crate::service::Services;
use std::time::Duration;
pub(super) fn spawn(schedule: Services) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match schedule.dispatch.reap_expired().await {
                Ok((_, n)) if n > 0 => eprintln!(
                    "Lease reaper deferred {n} inconsistent/unavailable rows; resources retained."
                ),
                Err(_) => eprintln!("Lease reaper deferred; storage or state unavailable."),
                _ => {}
            }
        }
    })
}
