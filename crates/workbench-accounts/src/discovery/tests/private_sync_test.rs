use super::*;
use crate::discovery::private_sync::{import, Event};

fn event(id: &str, author: &str) -> Event {
    Event {
        at: 42,
        work: discovery_work_from_source(work(Source::Jm, id, &[author])),
    }
}

#[tokio::test]
async fn private_delivery_rechecks_author_and_preserves_markers_on_retry() {
    let (_root, _backend, service, scopes) = setup().await;
    follow(&service, &scopes[0], "Author A", true).await;
    let context = service.discovery_context(scopes.clone()).await.unwrap();
    let run = "a".repeat(64);
    let deliver = || vec![event("100", "Author A"), event("101", "Other")];
    let revision = import(&service.discovery, &context, &run, deliver())
        .unwrap()
        .unwrap();
    assert_eq!(
        import(&service.discovery, &context, &run, deliver()).unwrap(),
        Some(revision)
    );
    assert_eq!(
        import(&service.discovery, &context, &"b".repeat(64), deliver()).unwrap(),
        None
    );
    let view = service.discovery_read(scopes.clone()).await.unwrap();
    assert_eq!(view.records.len(), 1);
    assert_eq!(
        view.records[0].first_discovered_run_id.as_deref(),
        Some(run.as_str())
    );
    assert_eq!(view.last_successful_check.unwrap().id, run);
    assert!(!view.last_check.unwrap().all_followed);
    assert!(view.authors.iter().all(|a| a.last_complete_at.is_none()));
    follow(&service, &scopes[0], "Author A", false).await;
    assert!(import(
        &service.discovery,
        &context,
        &"c".repeat(64),
        vec![event("102", "Author A")]
    )
    .is_err());
}

#[tokio::test]
async fn private_delivery_does_not_overwrite_manual_history_or_race_active_checks() {
    let (_root, backend, service, scopes) = setup().await;
    follow(&service, &scopes[0], "Author A", true).await;
    backend.put(
        Source::Jm,
        "Author A",
        1,
        page(1, 1, vec![work(Source::Jm, "100", &["Author A"])]),
    );
    service
        .discovery_start(scopes.clone(), vec![])
        .await
        .unwrap();
    let before = finish(&service, &scopes).await;
    let context = service.discovery_context(scopes.clone()).await.unwrap();
    let run = "d".repeat(64);
    service.discovery.memory.lock().unwrap().active = true;
    assert!(import(
        &service.discovery,
        &context,
        &run,
        vec![event("102", "Author A")]
    )
    .is_err());
    service.discovery.memory.lock().unwrap().active = false;
    import(
        &service.discovery,
        &context,
        &run,
        vec![event("100", "Author A"), event("102", "Author A")],
    )
    .unwrap();
    let view = service.discovery_read(scopes).await.unwrap();
    assert_eq!(view.records.len(), 2);
    assert!(view.records.contains(&before.records[0]));
    assert_eq!(
        view.records
            .iter()
            .filter(|r| r.first_discovered_run_id.as_ref() == Some(&run))
            .count(),
        1
    );
}
