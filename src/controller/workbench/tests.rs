use super::*;
use crate::contracts::v1::AuthContext;

fn auth(id: &str, expire: i64) -> HttpAuthorization {
    HttpAuthorization {
        credential: None,
        read_only: false,
        actor: AuthContext {
            principal_id: id.to_owned(),
            global_admin: false,
            request_id: String::new(),
            web_session_id: None,
        },
        expires_at: expire,
    }
}
#[test]
fn global_budget_is_shared_and_recoverable() {
    let total = AtomicUsize::new(0);
    let unit = OBSERVE_GLOBAL_CACHE_BYTES / 4;
    for _ in 0..4 {
        assert!(resize_cache(&total, 0, unit));
    }
    assert!(!resize_cache(&total, 0, 1));
    assert!(!resize_cache(&total, unit, unit + 1));
    assert_eq!(
        total.load(AtomicOrdering::Acquire),
        OBSERVE_GLOBAL_CACHE_BYTES
    );
    assert!(resize_cache(&total, unit, 0));
    assert!(resize_cache(&total, 0, unit));
}
#[test]
fn direct_serialization_preserves_snapshot_delta_and_charge() {
    let mut sub = Sub {
        query: serde_json::from_value(json!({"topic":"tasks"})).unwrap(),
        request: "r".repeat(64),
        previous: None,
        seq: 0,
        previous_bytes: 0,
    };
    let id = "i".repeat(64);
    let page = ObservationPage {
        rows: vec![
            json!({"id":"a","value":"quote \"\\\n😀"}),
            json!({"id":"b","value":"old".repeat(80000)}),
            json!({"id":"c","value":"keep"}),
        ],
        meta: json!({"label":"反斜线\\","total":3}),
    };
    let count = wire_length(&page).unwrap();
    assert_eq!(count, serde_json::to_vec(&page).unwrap().len());
    let expected = json!({"type":"snapshot","id":id,"request":sub.request,"seq":1,"version":1,"rows":page.rows,"meta":page.meta}).to_string();
    assert_eq!(
        packet(&id, &mut sub, page.clone(), count).unwrap(),
        Some(expected)
    );
    assert_eq!(packet(&id, &mut sub, page, count).unwrap(), None);
    assert_eq!(sub.seq, 1);
    let changed = ObservationPage {
        rows: vec![
            json!({"id":"c","value":"keep"}),
            json!({"id":"b","value":"new😀".repeat(80000)}),
            json!({"id":"d","value":"added"}),
        ],
        meta: json!({"label":"updated","total":3}),
    };
    let count = wire_length(&changed).unwrap();
    assert_eq!(count, serde_json::to_vec(&changed).unwrap().len());
    let expected = json!({"type":"delta","id":id,"request":sub.request,"seq":2,"base":1,"version":2,
            "upsert":[changed.rows[1],changed.rows[2]],"remove":["a"],"order":["c","b","d"],"meta":changed.meta}).to_string();
    assert_eq!(
        packet(&id, &mut sub, changed.clone(), count).unwrap(),
        Some(expected)
    );
    assert_eq!(sub.seq, 2);
    assert_eq!(sub.previous, Some(changed));
}
#[test]
fn every_part_fits_and_reassembles_exactly() {
    let text = json!({"rows":[{"id":"x","text":"\\\"\u{0001}😀".repeat(100000)}]}).to_string();
    assert!(text.len() > OBSERVE_FRAME_BYTES && text.len() < OBSERVE_PACKET_BYTES);
    let parts = packet_pieces(&text);
    let mut reconstructed = String::new();
    for (i, piece) in parts.iter().enumerate() {
        let part = encode_part("id", "request", 4, i, parts.len(), text.len(), piece);
        assert!(part.len() <= OBSERVE_FRAME_BYTES);
        assert_eq!(
            part,
            json!({"type":"part","id":"id","request":"request","seq":4,
                "index":i,"count":parts.len(),"bytes":text.len(),"data":piece})
            .to_string()
        );
        let v: Value = serde_json::from_str(&part).unwrap();
        assert_eq!(v["index"], i);
        assert_eq!(v["count"], parts.len());
        assert_eq!(v["bytes"], text.len());
        reconstructed.push_str(v["data"].as_str().unwrap());
    }
    assert_eq!(reconstructed, text);
}
#[test]
fn ticket_deadlines_and_subject_budget() {
    let now = Instant::now();
    let future = Utc::now().timestamp() + 300;
    let mut tickets = HashMap::new();
    for _ in 0..SUBJECT_TICKET_BUDGET {
        tickets.insert(
            Uuid::new_v4(),
            Ticket {
                deadline: now + TICKET_TTL,
                auth: auth("A", future),
                proof: None,
            },
        );
    }
    assert!(!has_ticket_capacity(&tickets, &auth("A", future)));
    assert!(has_ticket_capacity(&tickets, &auth("B", future)));
    tickets.insert(
        Uuid::new_v4(),
        Ticket {
            deadline: now,
            auth: auth("A", future),
            proof: Some(Uuid::new_v4()),
        },
    );
    tickets.insert(
        Uuid::new_v4(),
        Ticket {
            deadline: now + TICKET_TTL,
            auth: auth("A", future - 301),
            proof: Some(Uuid::new_v4()),
        },
    );
    prune_tickets(&mut tickets, now);
    assert_eq!(tickets.len(), SUBJECT_TICKET_BUDGET);
    prune_tickets(&mut tickets, now + TICKET_TTL);
    assert!(tickets.is_empty());
}
#[test]
fn handshake_requires_one_exact_protocol_tuple() {
    let attempt = Uuid::new_v4();
    let proof = Uuid::new_v4();
    let mut h = HeaderMap::new();
    let valid = format!("{OBSERVE_PROTOCOL}, cp-attempt.{attempt}, cp-proof.{proof}");
    h.insert(header::SEC_WEBSOCKET_PROTOCOL, valid.parse().unwrap());
    assert_eq!(handshake_proof(&h), Some((attempt, proof)));
    h.append(header::SEC_WEBSOCKET_PROTOCOL, valid.parse().unwrap());
    assert_eq!(handshake_proof(&h), None);
    h.insert(
        header::SEC_WEBSOCKET_PROTOCOL,
        format!("{valid},unexpected").parse().unwrap(),
    );
    assert_eq!(handshake_proof(&h), None);
}
#[test]
fn spa_route_allowlist_accepts_new_routes_and_rejects_legacy_paths() {
    let pid = Uuid::new_v4().to_string();
    let rid = Uuid::new_v4().to_string();
    for p in [
        "",
        "inbox",
        "requirements",
        "projects",
        "connections",
        "settings",
    ] {
        assert_eq!(spa_asset_name(p), Some("index.html"), "{p}");
    }
    assert_eq!(
        spa_asset_name(&format!("requirements/{rid}")),
        Some("index.html")
    );
    assert_eq!(
        spa_asset_name(&format!("requirements/{pid}/{rid}")),
        Some("index.html")
    );
    assert_eq!(
        spa_asset_name(&format!("projects/{pid}")),
        Some("index.html")
    );
    assert_eq!(
        spa_asset_name(&format!("projects/{pid}/policy")),
        Some("index.html")
    );
    assert_eq!(
        spa_asset_name(&format!("connections/{pid}")),
        Some("index.html")
    );
    assert_eq!(spa_asset_name("connect"), Some("connect.html"));
    assert_eq!(
        spa_asset_name("_app/immutable/a.js"),
        Some("_app/immutable/a.js")
    );
    // Deprecated routes and unknown paths must 404.
    for bad in [
        "tasks",
        "agents",
        "overview",
        "projects/not-a-uuid",
        &format!("projects/{pid}/unknown"),
    ] {
        assert_eq!(spa_asset_name(bad), None, "{bad}");
    }
}
