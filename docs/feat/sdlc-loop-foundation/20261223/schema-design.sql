-- Co-Partner v1 SQLite physical design only — not an application migration.
-- Execute on a disposable database to validate structural constraints.
-- Application-managed timestamps are UTC epoch milliseconds. Canonical UUID/OID,
-- JSON shapes, string bounds and business transitions are validated by domains.
PRAGMA foreign_keys = ON;
BEGIN;

CREATE TABLE principals (
    id TEXT PRIMARY KEY,
    issuer TEXT NOT NULL,
    subject TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('HUMAN','EXECUTOR','SCHEDULER','SYSTEM')),
    display_name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
    created_at_ms INTEGER NOT NULL CHECK (created_at_ms >= 0),
    UNIQUE (issuer,subject)
) STRICT;

CREATE TABLE executor_profiles (
    principal_id TEXT PRIMARY KEY REFERENCES principals(id),
    engine TEXT NOT NULL,
    model_label TEXT,
    capabilities_json TEXT NOT NULL CHECK (json_valid(capabilities_json) AND json_type(capabilities_json)='array'),
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    updated_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    repository_url TEXT NOT NULL,
    target_ref TEXT NOT NULL,
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
    policy_version INTEGER NOT NULL CHECK (policy_version >= 1),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    FOREIGN KEY (id,policy_version) REFERENCES project_policies(project_id,version) DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE TABLE project_members (
    project_id TEXT NOT NULL REFERENCES projects(id),
    principal_id TEXT NOT NULL REFERENCES principals(id),
    role TEXT NOT NULL CHECK (role IN ('OWNER','EDITOR','DISPATCHER','DEVELOPER','VALIDATOR','REVIEWER','VERIFIER','READER')),
    created_at_ms INTEGER NOT NULL,
    revoked_at_ms INTEGER,
    PRIMARY KEY (project_id,principal_id,role)
) STRICT;
CREATE INDEX ix_member_principal ON project_members(principal_id,project_id) WHERE revoked_at_ms IS NULL;

CREATE TABLE project_policies (
    project_id TEXT NOT NULL REFERENCES projects(id),
    version INTEGER NOT NULL CHECK (version >= 1),
    policy_json TEXT NOT NULL CHECK (json_valid(policy_json) AND json_type(policy_json)='object'),
    digest TEXT NOT NULL CHECK (length(digest)=64),
    created_by TEXT NOT NULL REFERENCES principals(id),
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,version)
) STRICT;

CREATE TABLE requirements (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    external_ref TEXT,
    head_version INTEGER NOT NULL CHECK (head_version >= 1),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    created_by TEXT NOT NULL REFERENCES principals(id),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,external_ref),
    FOREIGN KEY (project_id,id,head_version) REFERENCES requirement_versions(project_id,requirement_id,version) DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE INDEX ix_requirements_project ON requirements(project_id,updated_at_ms DESC,id);

CREATE TABLE requirement_versions (
    project_id TEXT NOT NULL,
    requirement_id TEXT NOT NULL,
    version INTEGER NOT NULL CHECK (version >= 1),
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    body_markdown TEXT NOT NULL,
    acceptance_json TEXT NOT NULL CHECK (json_valid(acceptance_json) AND json_type(acceptance_json)='array'),
    references_json TEXT NOT NULL CHECK (json_valid(references_json) AND json_type(references_json)='array'),
    priority INTEGER NOT NULL CHECK (priority BETWEEN 0 AND 100),
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256)=64),
    created_by TEXT NOT NULL REFERENCES principals(id),
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,requirement_id,version),
    FOREIGN KEY (project_id,requirement_id) REFERENCES requirements(project_id,id)
) STRICT;

CREATE TABLE requirement_runs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    requirement_id TEXT NOT NULL,
    requirement_version INTEGER NOT NULL,
    run_no INTEGER NOT NULL CHECK (run_no >= 1),
    policy_version INTEGER NOT NULL,
    base_sha TEXT NOT NULL CHECK (length(base_sha) IN (40,64)),
    delivery_item_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('ACTIVE','PAUSED','CANCELLING','CANCELLED','DONE')),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    activated_by TEXT NOT NULL REFERENCES principals(id),
    rerun_from_id TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    ended_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,requirement_id,id),
    UNIQUE (project_id,requirement_id,run_no),
    FOREIGN KEY (project_id,requirement_id,requirement_version) REFERENCES requirement_versions(project_id,requirement_id,version),
    FOREIGN KEY (project_id,policy_version) REFERENCES project_policies(project_id,version),
    FOREIGN KEY (project_id,requirement_id,rerun_from_id) REFERENCES requirement_runs(project_id,requirement_id,id),
    FOREIGN KEY (project_id,id,delivery_item_id) REFERENCES work_items(project_id,run_id,id) DEFERRABLE INITIALLY DEFERRED,
    CHECK ((state IN ('DONE','CANCELLED')) = (ended_at_ms IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX uq_active_requirement_run ON requirement_runs(project_id,requirement_id) WHERE state IN ('ACTIVE','PAUSED','CANCELLING');
CREATE INDEX ix_run_project_state ON requirement_runs(project_id,state,created_at_ms,id);

CREATE TABLE work_items (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    plan_key TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('CHANGE','ANCHOR')),
    title TEXT NOT NULL,
    instructions TEXT NOT NULL,
    criterion_ids_json TEXT NOT NULL CHECK (json_valid(criterion_ids_json) AND json_type(criterion_ids_json)='array'),
    allowed_paths_json TEXT NOT NULL CHECK (json_valid(allowed_paths_json) AND json_type(allowed_paths_json)='array'),
    required_capabilities_json TEXT NOT NULL CHECK (json_valid(required_capabilities_json) AND json_type(required_capabilities_json)='array'),
    resource_keys_json TEXT NOT NULL CHECK (json_valid(resource_keys_json) AND json_type(resource_keys_json)='array'),
    priority INTEGER NOT NULL CHECK (priority BETWEEN 0 AND 100),
    phase TEXT NOT NULL CHECK (phase IN ('DEVELOP','VALIDATE','REVIEW','DELIVER')),
    state TEXT NOT NULL CHECK (state IN ('QUEUED','RUNNING','RETRY_WAIT','PAUSED','BLOCKED','NEEDS_INPUT','APPROVED','CANCELLED','DONE')),
    block_reason TEXT,
    paused_from TEXT CHECK (paused_from IN ('QUEUED','RETRY_WAIT','BLOCKED')),
    candidate_epoch INTEGER NOT NULL DEFAULT 0 CHECK (candidate_epoch >= 0),
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    fence_seq INTEGER NOT NULL DEFAULT 0 CHECK (fence_seq >= 0),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    available_at_ms INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    ended_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,run_id,id),
    UNIQUE (project_id,run_id,plan_key),
    FOREIGN KEY (project_id,run_id) REFERENCES requirement_runs(project_id,id),
    FOREIGN KEY (project_id,id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha) DEFERRABLE INITIALLY DEFERRED,
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK ((state='PAUSED') = (paused_from IS NOT NULL)),
    CHECK (phase<>'DELIVER' OR role='ANCHOR'),
    CHECK (state<>'APPROVED' OR (phase='DELIVER' AND role='ANCHOR')),
    CHECK ((state IN ('DONE','CANCELLED')) = (ended_at_ms IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX uq_single_anchor ON work_items(project_id,run_id) WHERE role='ANCHOR';
CREATE INDEX ix_claim_queue ON work_items(project_id,phase,priority DESC,available_at_ms,created_at_ms,id)
    WHERE state IN ('QUEUED','RETRY_WAIT');
CREATE INDEX ix_item_run_state ON work_items(project_id,run_id,state,id);

CREATE TABLE work_item_dependencies (
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    depends_on_id TEXT NOT NULL,
    PRIMARY KEY (project_id,run_id,work_item_id,depends_on_id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,run_id,depends_on_id) REFERENCES work_items(project_id,run_id,id),
    CHECK (work_item_id <> depends_on_id)
) STRICT;
CREATE INDEX ix_dependency_reverse ON work_item_dependencies(project_id,run_id,depends_on_id,work_item_id);

CREATE TABLE executions (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    phase TEXT NOT NULL CHECK (phase IN ('DEVELOP','VALIDATE','REVIEW')),
    attempt_no INTEGER NOT NULL CHECK (attempt_no >= 1),
    fence INTEGER NOT NULL CHECK (fence >= 1),
    principal_id TEXT NOT NULL REFERENCES principals(id),
    engine TEXT,
    model_label TEXT,
    state TEXT NOT NULL CHECK (state IN ('LEASED','RUNNING','SUCCEEDED','FAILED','BLOCKED','NEEDS_INPUT','ABORTED','EXPIRED','REVOKED')),
    lease_duration_ms INTEGER NOT NULL CHECK (lease_duration_ms > 0),
    leased_at_ms INTEGER NOT NULL,
    lease_expires_at_ms INTEGER NOT NULL,
    hard_deadline_ms INTEGER NOT NULL,
    heartbeat_seq INTEGER NOT NULL DEFAULT 0 CHECK (heartbeat_seq >= 0),
    last_heartbeat_at_ms INTEGER,
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch >= 0),
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    work_ref TEXT NOT NULL,
    external_ref TEXT,
    outcome_code TEXT,
    summary TEXT,
    ended_at_ms INTEGER,
    reconciliation_state TEXT NOT NULL DEFAULT 'NOT_REQUIRED' CHECK (reconciliation_state IN ('NOT_REQUIRED','PENDING','RESOLVED')),
    reconciliation_outcome TEXT CHECK (reconciliation_outcome IN ('STOPPED','NO_EFFECT','EFFECT_OBSERVED','UNKNOWN')),
    reconciled_by TEXT REFERENCES principals(id),
    reconciled_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    UNIQUE (project_id,work_item_id,phase,attempt_no),
    UNIQUE (project_id,work_item_id,fence),
    UNIQUE (project_id,work_ref),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK (lease_expires_at_ms > leased_at_ms AND lease_expires_at_ms <= hard_deadline_ms),
    CHECK ((state IN ('LEASED','RUNNING')) = (ended_at_ms IS NULL))
) STRICT;
CREATE UNIQUE INDEX uq_live_attempt ON executions(project_id,work_item_id) WHERE state IN ('LEASED','RUNNING');
CREATE INDEX ix_execution_expiry ON executions(lease_expires_at_ms,id) WHERE state IN ('LEASED','RUNNING');
CREATE INDEX ix_exec_project_actor ON executions(project_id,principal_id,state,leased_at_ms);
CREATE INDEX ix_exec_reconcile ON executions(project_id,reconciliation_state,ended_at_ms) WHERE reconciliation_state='PENDING';

CREATE TABLE candidates (
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    epoch INTEGER NOT NULL CHECK (epoch > 0),
    sha TEXT NOT NULL CHECK (length(sha) IN (40,64)),
    development_execution_id TEXT NOT NULL,
    created_by TEXT NOT NULL REFERENCES principals(id),
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,work_item_id,epoch),
    UNIQUE (project_id,work_item_id,epoch,sha),
    UNIQUE (project_id,development_execution_id),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,development_execution_id) REFERENCES executions(project_id,work_item_id,id)
) STRICT;

CREATE TABLE resource_reservations (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    execution_id TEXT NOT NULL,
    resource_key TEXT NOT NULL,
    reserved_at_ms INTEGER NOT NULL,
    released_at_ms INTEGER,
    release_reason TEXT,
    FOREIGN KEY (project_id,execution_id) REFERENCES executions(project_id,id),
    UNIQUE (project_id,execution_id,resource_key)
) STRICT;
CREATE UNIQUE INDEX uq_active_resource ON resource_reservations(project_id,resource_key) WHERE released_at_ms IS NULL;

CREATE TABLE evidence (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    execution_id TEXT,
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch >= 0),
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    kind TEXT NOT NULL CHECK (kind IN ('COMMIT','TEST','CI','LOG','BUILD','ARTIFACT','RECONCILIATION','DELIVERY')),
    source TEXT NOT NULL,
    check_key TEXT,
    external_ref TEXT,
    uri TEXT,
    sha256 TEXT CHECK (length(sha256)=64),
    conclusion TEXT NOT NULL CHECK (conclusion IN ('PASS','FAIL','UNKNOWN','INFO')),
    metadata_json TEXT NOT NULL CHECK (json_valid(metadata_json) AND json_type(metadata_json)='object'),
    verification TEXT NOT NULL CHECK (verification IN ('REPORTED','VERIFIED','REJECTED')),
    source_check_ref TEXT,
    verified_by TEXT REFERENCES principals(id),
    verified_at_ms INTEGER,
    created_by TEXT NOT NULL REFERENCES principals(id),
    created_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK (kind IN ('LOG','RECONCILIATION') OR candidate_sha IS NOT NULL),
    CHECK (verification='REPORTED' OR (verified_by IS NOT NULL AND verified_at_ms IS NOT NULL AND source_check_ref IS NOT NULL))
) STRICT;
CREATE INDEX ix_evidence_gate ON evidence(project_id,work_item_id,candidate_epoch,candidate_sha,kind,check_key,verification,created_at_ms,id);
CREATE INDEX ix_evidence_execution ON evidence(project_id,execution_id,created_at_ms,id);

CREATE TABLE reviews (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    execution_id TEXT NOT NULL,
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    target_sha TEXT NOT NULL CHECK (length(target_sha) IN (40,64)),
    reviewer_id TEXT NOT NULL REFERENCES principals(id),
    verdict TEXT NOT NULL CHECK (verdict IN ('APPROVE','REQUEST_CHANGES')),
    summary TEXT NOT NULL,
    criterion_results_json TEXT NOT NULL CHECK (json_valid(criterion_results_json) AND json_type(criterion_results_json)='array'),
    created_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    UNIQUE (project_id,execution_id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,target_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha)
) STRICT;
CREATE INDEX ix_review_gate ON reviews(project_id,work_item_id,candidate_epoch,target_sha,reviewer_id,verdict);

CREATE TABLE findings (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    origin_review_id TEXT NOT NULL,
    severity TEXT NOT NULL CHECK (severity IN ('BLOCKER','HIGH','MEDIUM','LOW','INFO')),
    fingerprint TEXT NOT NULL,
    location TEXT,
    description TEXT NOT NULL,
    reproduction TEXT,
    status TEXT NOT NULL CHECK (status IN ('OPEN','RESOLVED')),
    resolution_review_id TEXT,
    resolution_sha TEXT CHECK (length(resolution_sha) IN (40,64)),
    created_at_ms INTEGER NOT NULL,
    resolved_at_ms INTEGER,
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,origin_review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,resolution_review_id) REFERENCES reviews(project_id,work_item_id,id),
    CHECK ((status='RESOLVED' AND resolution_review_id IS NOT NULL AND resolution_sha IS NOT NULL AND resolved_at_ms IS NOT NULL)
        OR (status='OPEN' AND resolution_review_id IS NULL AND resolution_sha IS NULL AND resolved_at_ms IS NULL))
) STRICT;
CREATE UNIQUE INDEX uq_open_finding ON findings(project_id,work_item_id,fingerprint) WHERE status='OPEN';
CREATE INDEX ix_finding_status ON findings(project_id,work_item_id,status,severity,id);

CREATE TABLE review_finding_links (
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    review_id TEXT NOT NULL,
    finding_id TEXT NOT NULL,
    relation TEXT NOT NULL CHECK (relation IN ('REPORTED','RESOLVED')),
    PRIMARY KEY (project_id,review_id,finding_id,relation),
    FOREIGN KEY (project_id,work_item_id,review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,finding_id) REFERENCES findings(project_id,work_item_id,id)
) STRICT;

CREATE TABLE review_evidence (
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    review_id TEXT NOT NULL,
    evidence_id TEXT NOT NULL,
    PRIMARY KEY (project_id,review_id,evidence_id),
    FOREIGN KEY (project_id,work_item_id,review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,evidence_id) REFERENCES evidence(project_id,work_item_id,id)
) STRICT;

CREATE TABLE decisions (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    execution_id TEXT NOT NULL,
    question TEXT NOT NULL,
    options_json TEXT NOT NULL CHECK (json_valid(options_json) AND json_type(options_json)='array'),
    allow_free_text INTEGER NOT NULL CHECK (allow_free_text IN (0,1)),
    state TEXT NOT NULL CHECK (state IN ('OPEN','RESOLVED','CANCELLED')),
    response_json TEXT CHECK (json_valid(response_json)),
    requested_by TEXT NOT NULL REFERENCES principals(id),
    resolved_by TEXT REFERENCES principals(id),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    created_at_ms INTEGER NOT NULL,
    resolved_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,execution_id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    CHECK (state<>'RESOLVED' OR (response_json IS NOT NULL AND resolved_by IS NOT NULL AND resolved_at_ms IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX uq_open_decision ON decisions(project_id,work_item_id) WHERE state='OPEN';
CREATE INDEX ix_decision_run ON decisions(project_id,run_id,state,created_at_ms,id);

CREATE TABLE deliveries (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    candidate_sha TEXT NOT NULL CHECK (length(candidate_sha) IN (40,64)),
    target_ref TEXT NOT NULL,
    expected_target_sha TEXT NOT NULL CHECK (length(expected_target_sha) IN (40,64)),
    mode TEXT NOT NULL CHECK (mode IN ('MANUAL_ACCEPT','VERIFIED_MERGE','VERIFIED_RELEASE')),
    state TEXT NOT NULL CHECK (state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN','ACCEPTED','FAILED','CANCELLED')),
    authorized_by TEXT NOT NULL REFERENCES principals(id),
    confirmed_by TEXT REFERENCES principals(id),
    external_ref TEXT,
    observed_sha TEXT CHECK (length(observed_sha) IN (40,64)),
    reason TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision >= 1),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    ended_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((state IN ('ACCEPTED','FAILED','CANCELLED')) = (ended_at_ms IS NOT NULL)),
    CHECK (state<>'ACCEPTED' OR confirmed_by IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX uq_open_delivery ON deliveries(project_id,run_id) WHERE state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN');
CREATE UNIQUE INDEX uq_accepted_delivery ON deliveries(project_id,run_id) WHERE state='ACCEPTED';

CREATE TABLE delivery_evidence (
    project_id TEXT NOT NULL,
    work_item_id TEXT NOT NULL,
    delivery_id TEXT NOT NULL,
    evidence_id TEXT NOT NULL,
    PRIMARY KEY (project_id,delivery_id,evidence_id),
    FOREIGN KEY (project_id,work_item_id,delivery_id) REFERENCES deliveries(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,evidence_id) REFERENCES evidence(project_id,work_item_id,id)
) STRICT;

CREATE TABLE external_operations (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    execution_id TEXT,
    delivery_id TEXT,
    operation_kind TEXT NOT NULL,
    operation_key TEXT NOT NULL,
    input_digest TEXT NOT NULL CHECK (length(input_digest)=64),
    state TEXT NOT NULL CHECK (state IN ('INTENDED','SENT','SUCCEEDED','FAILED','UNKNOWN','CANCELLED')),
    provider_ref TEXT,
    outcome_summary TEXT,
    created_by TEXT NOT NULL REFERENCES principals(id),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,operation_key),
    FOREIGN KEY (project_id,execution_id) REFERENCES executions(project_id,id),
    FOREIGN KEY (project_id,delivery_id) REFERENCES deliveries(project_id,id),
    CHECK ((execution_id IS NOT NULL) <> (delivery_id IS NOT NULL))
) STRICT;
CREATE INDEX ix_external_reconcile ON external_operations(project_id,state,updated_at_ms,id) WHERE state IN ('INTENDED','SENT','UNKNOWN');

CREATE TABLE idempotency_receipts (
    principal_id TEXT NOT NULL REFERENCES principals(id),
    scope_key TEXT NOT NULL,
    project_id TEXT REFERENCES projects(id),
    tool_name TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    request_sha256 TEXT NOT NULL CHECK (length(request_sha256)=64),
    result_json TEXT NOT NULL CHECK (json_valid(result_json) AND json_type(result_json)='object'),
    created_at_ms INTEGER NOT NULL,
    purge_after_ms INTEGER,
    PRIMARY KEY (principal_id,scope_key,tool_name,idempotency_key),
    CHECK ((project_id IS NULL AND scope_key='GLOBAL') OR (project_id IS NOT NULL AND scope_key=project_id))
) STRICT;
CREATE INDEX ix_receipt_purge ON idempotency_receipts(purge_after_ms) WHERE purge_after_ms IS NOT NULL;

CREATE TABLE audit_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT REFERENCES projects(id),
    aggregate_type TEXT NOT NULL,
    aggregate_id TEXT NOT NULL,
    event_type TEXT NOT NULL,
    actor_id TEXT NOT NULL REFERENCES principals(id),
    request_id TEXT NOT NULL,
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json) AND json_type(payload_json)='object'),
    occurred_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX ix_audit_project_seq ON audit_events(project_id,seq);
CREATE INDEX ix_audit_aggregate ON audit_events(project_id,aggregate_type,aggregate_id,seq);

COMMIT;
