use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use co_partner_contracts::{CreateRequirement, Requirement, RequirementError, RequirementStatus};
use co_partner_domain::RequirementDomain;
use co_partner_infrastructure::RequirementRepository;

// Deliberately test-only. It does not replace native PostgreSQL verification.
#[derive(Default)]
struct TestRepository(Mutex<HashMap<String, Requirement>>);

impl RequirementRepository for TestRepository {
    fn insert(&self, requirement: Requirement) -> Result<Requirement, RequirementError> {
        let mut records = self.0.lock().unwrap();
        if records.contains_key(&requirement.id) {
            return Err(RequirementError::AlreadyExists);
        }
        records.insert(requirement.id.clone(), requirement.clone());
        Ok(requirement)
    }

    fn get(&self, id: &str) -> Result<Requirement, RequirementError> {
        self.0
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or(RequirementError::NotFound)
    }

    fn replace_if_revision(
        &self,
        expected_revision: u64,
        requirement: Requirement,
    ) -> Result<Requirement, RequirementError> {
        let mut records = self.0.lock().unwrap();
        let current = records
            .get(&requirement.id)
            .ok_or(RequirementError::NotFound)?;
        if current.revision != expected_revision {
            return Err(RequirementError::Conflict);
        }
        records.insert(requirement.id.clone(), requirement.clone());
        Ok(requirement)
    }
}

fn input() -> CreateRequirement {
    CreateRequirement {
        id: "REQ-1".into(),
        title: "Register a task".into(),
        description: "Store an executable requirement.".into(),
        acceptance_criteria: vec!["A durable requirement can be read.".into()],
    }
}

fn domain() -> RequirementDomain {
    RequirementDomain::new(Arc::new(TestRepository::default()))
}

#[test]
fn create_starts_as_draft() {
    let result = domain().create(input()).unwrap();
    assert_eq!(result.status, RequirementStatus::Draft);
    assert_eq!(result.content_version, 1);
    assert_eq!(result.revision, 1);
}

#[test]
fn create_rejects_blank_title() {
    let mut command = input();
    command.title = " ".into();
    assert!(matches!(
        domain().create(command),
        Err(RequirementError::InvalidInput(_))
    ));
}

#[test]
fn create_rejects_duplicate_id() {
    let domain = domain();
    domain.create(input()).unwrap();
    assert_eq!(domain.create(input()), Err(RequirementError::AlreadyExists));
}

#[test]
fn activate_freezes_complete_draft() {
    let domain = domain();
    let draft = domain.create(input()).unwrap();
    let ready = domain.activate(&draft.id).unwrap();
    assert_eq!(ready.status, RequirementStatus::Ready);
    assert_eq!(ready.content_version, draft.content_version);
    assert_eq!(ready.revision, draft.revision + 1);
}

#[test]
fn activate_rejects_missing_criteria() {
    let domain = domain();
    let mut command = input();
    command.acceptance_criteria.clear();
    let draft = domain.create(command).unwrap();
    assert!(matches!(
        domain.activate(&draft.id),
        Err(RequirementError::InvalidInput(_))
    ));
}

#[test]
fn activate_is_idempotent() {
    let domain = domain();
    let draft = domain.create(input()).unwrap();
    let first = domain.activate(&draft.id).unwrap();
    assert_eq!(domain.activate(&draft.id).unwrap(), first);
}

#[test]
fn activate_reports_missing_requirement() {
    assert_eq!(
        domain().activate("missing"),
        Err(RequirementError::NotFound)
    );
}

#[test]
fn create_rejects_blank_id() {
    let mut command = input();
    command.id = " ".into();
    assert!(matches!(
        domain().create(command),
        Err(RequirementError::InvalidInput("id"))
    ));
}

#[test]
fn activate_rejects_blank_description() {
    let domain = domain();
    let mut command = input();
    command.description = " ".into();
    let draft = domain.create(command).unwrap();
    assert!(matches!(
        domain.activate(&draft.id),
        Err(RequirementError::InvalidInput("description"))
    ));
}

#[test]
fn activate_rejects_blank_criterion() {
    let domain = domain();
    let mut command = input();
    command.acceptance_criteria.push(" ".into());
    let draft = domain.create(command).unwrap();
    assert!(matches!(
        domain.activate(&draft.id),
        Err(RequirementError::InvalidInput("acceptance_criteria"))
    ));
}
