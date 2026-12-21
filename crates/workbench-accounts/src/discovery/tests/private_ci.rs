//! Independent Linux-only diagnostics. No OS vault, domains or production worker.
use super::*;
use crate::discovery::private_sync::Config;
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

#[tokio::test]
#[ignore = "CI loopback protocol diagnostic"]
async fn private_ci_real_client_to_sqlite_fixture() {
    let (_root, _backend, service, scopes) = setup().await;
    follow(&service, &scopes[0], "Artist", true).await;
    let context = service.discovery_context(scopes.clone()).await.unwrap();
    let mut child = Command::new("python3")
        .args(["-EB", "../../private-monitor/fixture_bridge.py"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{}", context.account_key).unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let config: Config = serde_json::from_value(serde_json::json!({
        "address":"127.0.0.1","localAddress":"127.0.0.1","port":line.trim().parse::<u16>().unwrap(),
        "token":"7".repeat(64),"accountKey":context.account_key
    }))
    .unwrap();
    // Production rejects even this fixture address, so provide a loopback-only client.
    assert!(config.client().is_err());
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap();
    let notices = AtomicUsize::new(0);
    service
        .private_round(&config, &client, None, true, &|_, _| {
            notices.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(notices.load(Ordering::SeqCst), 2);
    let view = service.discovery_read(scopes).await.unwrap();
    assert_eq!(view.records.len(), 1);
    assert_eq!(view.records[0].work.work_id, "11");
    assert_eq!(
        view.records[0].first_discovered_run_id.as_ref().unwrap(),
        &view.last_successful_check.unwrap().id
    );
}

#[test]
#[ignore = "CI isolated process high-water mark"]
fn private_ci_one_large_query_memory() {
    let _sources = workbench_sources::WorkbenchSources::new().unwrap();
    let mut traversal = Traversal::default();
    for n in 1..=1000 {
        let works = (1..=100)
            .map(|i| work(Source::Jm, &((n - 1) * 100 + i).to_string(), &["Artist"]))
            .collect();
        let page = page(n, 100000, works);
        let step = traversal.append(&page).unwrap();
        assert_eq!(step.complete, n == 1000);
        let records: Vec<_> = page
            .items
            .into_iter()
            .map(discovery_work_from_source)
            .collect();
        assert!(serde_json::to_vec(&records).unwrap().len() < 2 * 1024 * 1024);
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let peak: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    println!(
        "Synthetic reader rows={} rust_peak_kib={peak}",
        traversal.record_count
    );
    assert!(peak < 40 * 1024);
}
