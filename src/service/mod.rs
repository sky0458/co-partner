//! Typed handles for transport adapters. Only startup constructs this collection.
use crate::contracts::{identity::*, v1::*};
use crate::domain::*;
mod observer;
use observer::ObserverService;
mod identity;
use identity::IdentityService;
mod project;
use project::ProjectService;
mod requirement;
use requirement::RequirementService;
mod dispatch;
use dispatch::DispatchService;
mod execution;
use execution::ExecutionService;
mod evidence;
use evidence::EvidenceService;
mod review;
use review::ReviewService;
mod delivery;
use delivery::DeliveryService;
mod run;
use run::RunService;
mod work;
use work::WorkService;
mod decision;
use decision::DecisionService;
mod audit;
use audit::AuditService;
mod history;
use history::HistoryService;

#[derive(Clone)]
pub struct Services {
    pub observer: ObserverService,
    pub identity: IdentityService,
    pub project: ProjectService,
    pub requirement: RequirementService,
    pub dispatch: DispatchService,
    pub execution: ExecutionService,
    pub evidence: EvidenceService,
    pub review: ReviewService,
    pub delivery: DeliveryService,
    pub run: RunService,
    pub work: WorkService,
    pub decision: DecisionService,
    pub audit: AuditService,
    pub history: HistoryService,
}
impl Services {
    pub fn new(config: DomainConfig) -> Self {
        Self {
            observer: ObserverService {
                domain: config.observer(),
                work: config.work(),
                history: config.history(),
            },
            identity: IdentityService {
                domain: config.identity(),
            },
            project: ProjectService {
                domain: config.project(),
            },
            requirement: RequirementService {
                domain: config.requirement(),
            },
            dispatch: DispatchService {
                domain: config.dispatch(),
            },
            execution: ExecutionService {
                domain: config.execution(),
            },
            evidence: EvidenceService {
                domain: config.evidence(),
            },
            review: ReviewService {
                domain: config.review(),
                dispatch: config.dispatch(),
                execution: config.execution(),
                evidence: config.evidence(),
            },
            delivery: DeliveryService {
                domain: config.delivery(),
            },
            run: RunService {
                domain: config.run(),
            },
            work: WorkService {
                domain: config.work(),
            },
            decision: DecisionService {
                domain: config.decision(),
            },
            audit: AuditService {
                domain: config.audit(),
            },
            history: HistoryService {
                domain: config.history(),
            },
        }
    }
}
