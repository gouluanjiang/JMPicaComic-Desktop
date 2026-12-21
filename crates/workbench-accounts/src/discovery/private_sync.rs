//! Optional private replica. No sync settings, session secrets or endpoint URLs
//! are accepted from IPC. Only the pinned local account pair may export policy.
use super::*;
use reqwest::{redirect::Policy, Client};
use serde_json::{json, Value};
use std::{net::Ipv4Addr, sync::atomic::Ordering, time::Duration};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Config {
    address: Ipv4Addr,
    local_address: Ipv4Addr,
    port: u16,
    token: String,
    account_key: String,
}

fn digest_id(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Config {
    pub(super) fn client(&self) -> Result<Client> {
        if !self.address.is_private()
            || !self.local_address.is_private()
            || self.address == self.local_address
            || self.port < 1024
            || !digest_id(&self.account_key)
            || !digest_id(&self.token)
        {
            return Err(unavailable());
        }
        Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .local_address(std::net::IpAddr::V4(self.local_address))
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| unavailable())
    }

    async fn post(&self, client: &Client, endpoint: &str, body: Value) -> Result<Value> {
        let url = format!("http://{}:{}/v1/{endpoint}", self.address, self.port);
        let mut response = client
            .post(url)
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .map_err(|_| unavailable())?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(unavailable());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err(unavailable());
            }
            bytes.extend_from_slice(&chunk);
        }
        let answer: Value = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
        if answer["ok"] != true {
            return Err(unavailable());
        }
        Ok(answer)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    pub(super) at: u64,
    pub(super) work: DiscoveryWork,
}

#[derive(Deserialize)]
struct Batch {
    until: u64,
    next: u64,
    batch: String,
    events: Vec<Event>,
}

fn plan(context: &DiscoveryContext) -> Result<(String, Vec<AuthorQueryPolicy>)> {
    let mut policies = context.author_policies();
    policies.retain(|p| {
        policy_error(p).is_none()
            && author_query_error(&p.author) != Some("AUTHOR_QUERY_PLACEHOLDER")
    });
    let mut hasher = Sha256::new();
    hasher.update(b"private-policy-v1\0");
    hasher.update(context.account_key.as_bytes());
    hasher.update(context.following_revision.to_be_bytes());
    hasher.update(context.policy_revision.to_be_bytes());
    for policy in &policies {
        hasher.update(serde_json::to_vec(policy).map_err(|_| unavailable())?);
    }
    Ok((format!("{:x}", hasher.finalize()), policies))
}

impl<B: SourceBackend, V: Vault + 'static> AccountService<B, V> {
    /// Once per application process. No configuration means no timer, disk
    /// reads, network or changes to normal desktop checks.
    pub fn private_cold_start(
        self: &Arc<Self>,
        changed: impl Fn(DiscoveryScope, u64) + Send + Sync + 'static,
    ) {
        let Some(path) = std::env::var_os("JMPICA_PRIVATE_SYNC_CONFIG") else {
            return;
        };
        if self.discovery.private_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let Ok(bytes) = std::fs::read(path) else {
                return;
            };
            let Ok(config) = serde_json::from_slice::<Config>(&Zeroizing::new(bytes)) else {
                return;
            };
            let Ok(client) = config.client() else { return };
            let mut last = None;
            let mut pull = true;
            loop {
                // A failed startup pull remains pending. Follow edits signal
                // immediately, and the timer also catches policy file imports.
                match service
                    .private_round(&config, &client, last.as_deref(), pull, &changed)
                    .await
                {
                    Ok(id) => {
                        pull = false;
                        last = Some(id);
                    }
                    Err(_) => last = None,
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(if last.is_some() { 90 } else { 45 })) => {},
                    _ = service.discovery.private_dirty.notified() => tokio::time::sleep(Duration::from_secs(2)).await,
                }
            }
        });
    }

    pub(super) async fn private_round(
        &self,
        config: &Config,
        client: &Client,
        last: Option<&str>,
        pull: bool,
        changed: &(impl Fn(DiscoveryScope, u64) + Sync),
    ) -> Result<String> {
        let context = self
            .discovery_context(self.current_discovery_scopes().await?)
            .await?;
        if context.account_key != config.account_key {
            return Err(unavailable());
        }
        let (id, policies) = plan(&context)?;
        if last == Some(id.as_str()) && !pull {
            return Ok(id);
        }
        self.discovery_validate_context(&context)?;
        let result = config
            .post(
                client,
                "begin",
                json!({
                    "id":id,"pair":context.account_key, "count":policies.len(),
                    "following":context.following_revision, "policy":context.policy_revision
                }),
            )
            .await?;
        if result["installed"] != true {
            let mut offset = 0;
            while offset < policies.len() {
                self.discovery_validate_context(&context)?;
                let mut end = (offset + 96).min(policies.len());
                let body = loop {
                    let body = json!({"id":id, "offset":offset, "rows":policies[offset..end]});
                    if serde_json::to_vec(&body).map_err(|_| unavailable())?.len() <= 524_288 {
                        break body;
                    }
                    if end == offset + 1 {
                        return Err(unavailable());
                    }
                    end = offset + (end - offset) / 2;
                };
                config.post(client, "put", body).await?;
                offset = end;
            }
            self.discovery_validate_context(&context)?;
            config.post(client, "commit", json!({"id":id})).await?;
        }
        if pull {
            let mut after = 0;
            let mut until = 0;
            let mut batch = String::new();
            let mut pending = Vec::new();
            let mut size = 0;
            loop {
                self.discovery_validate_context(&context)?;
                let response = config
                    .post(
                        client,
                        "pull",
                        json!({"id":id, "after":after, "until":until}),
                    )
                    .await?;
                let page: Batch = serde_json::from_value(response).map_err(|_| unavailable())?;
                if !digest_id(&page.batch)
                    || (until != 0 && (until != page.until || batch != page.batch))
                    || page.next > page.until
                    || page.events.len() > 100
                    || (page.until > 0 && (page.next <= after || page.events.is_empty()))
                {
                    return Err(unavailable());
                }
                until = page.until;
                batch = page.batch;
                after = page.next;
                if until == 0 {
                    break;
                }
                size +=
                    serde_json::to_vec(&page.events.iter().map(|e| &e.work).collect::<Vec<_>>())
                        .map_err(|_| unavailable())?
                        .len();
                if size > 128 * 1024 * 1024 || pending.len() + page.events.len() > 50_000 {
                    return Err(unavailable());
                }
                pending.extend(page.events);
                if after == until {
                    self.discovery_validate_context(&context)?;
                    let captured = context.clone();
                    let control = Arc::clone(&self.discovery);
                    let run = batch.clone();
                    let revision = tokio::task::spawn_blocking(move || {
                        import(&control, &captured, &run, pending)
                    })
                    .await
                    .map_err(|_| unavailable())??;
                    self.discovery_validate_context(&context)?;
                    if let Some(revision) = revision {
                        for scope in context.scopes() {
                            changed(scope, revision);
                        }
                    }
                    config
                        .post(client, "ack", json!({"id":id,"until":until,"batch":batch}))
                        .await?;
                    break;
                }
            }
        }
        Ok(id)
    }
}

// Mark only previously unknown, locally reconfirmed IDs. Never replace a
// local detail, change an author's pagination range or manufacture deletions.
pub(super) fn import(
    control: &DiscoveryControl,
    context: &DiscoveryContext,
    run: &str,
    pending: Vec<Event>,
) -> Result<Option<u64>> {
    let mut memory = control.memory.lock().map_err(|_| unavailable())?;
    if memory.active {
        return Err(AccountError::new("BUSY"));
    }
    let check = || -> Result<()> {
        for identity in &context.identities {
            identity.lease.require_current()?;
        }
        Ok(())
    };
    check()?;
    let store = WorkbenchStore::open(&context.root).map_err(store_error)?;
    let document = store
        .read_discovery_for_observation(context.following_revision, context.policy_revision)
        .map_err(store_error)?;
    let account = document
        .value
        .accounts
        .iter()
        .find(|a| a.account_key == context.account_key);
    let previous = account.and_then(|a| a.last_check.as_ref());
    let mut known = HashMap::new();
    let mut confirmed = 0;
    for record in account.into_iter().flat_map(|a| &a.records) {
        known.insert((record.work.source, record.work.work_id.as_str()), record);
        confirmed += usize::from(context.record_matches(record));
    }
    let started = now()?;
    let mut changes = Vec::new();
    let mut scopes = HashSet::new();
    let mut ids = HashSet::new();
    for event in pending {
        if !event.work.is_valid() || event.at > MAX_SAFE_INTEGER {
            return Err(unavailable());
        }
        let key = (event.work.source, event.work.work_id.as_str());
        if !ids.insert((key.0, key.1.to_owned())) {
            return Err(unavailable());
        }
        if let Some(record) = known.get(&key) {
            // Recover a partially committed batch, including a missing receipt.
            if record.first_discovered_run_id.as_deref() == Some(run) {
                for author in context.confirmed_authors(record) {
                    scopes.insert((key.0, author));
                }
            }
            continue;
        }
        let mut record = observation_record(
            &context.account_key,
            event.work,
            event.at.min(started),
            None,
        );
        let authors = context.confirmed_authors(&record);
        if authors.is_empty() {
            continue;
        }
        for author in authors {
            scopes.insert((record.work.source, author));
        }
        record.scan_id = run.to_owned();
        record.first_discovered_run_id = Some(run.to_owned());
        changes.push(record);
    }
    if scopes.is_empty() {
        return Ok(None);
    }
    if changes.is_empty() {
        if let Some(saved) = previous.filter(|s| s.id == run) {
            check()?;
            if store
                .read_successful_scan(&context.account_key)
                .map_err(store_error)?
                .as_ref()
                != Some(saved)
            {
                store
                    .save_successful_scan(&context.account_key, saved.clone())
                    .map_err(store_error)?;
            }
            return Ok(Some(document.revision));
        }
        // An intervening manual check has its own newer markers.
        return Ok(None);
    }
    if confirmed + changes.len() > workbench_storage::MAX_CONFIRMED_CATALOG_RECORDS {
        return Err(AccountError::new("DISCOVERY_LIMIT"));
    }
    let summary = DiscoveryCheckSummary {
        id: run.to_owned(),
        started_at: started,
        finished_at: Some(started),
        phase: DiscoveryCheckPhase::Complete,
        mode: DiscoveryMode::Incremental,
        only_unfinished: false,
        first_catalog: false,
        all_followed: false,
        author_count: scopes.iter().map(|(_, a)| a).collect::<HashSet<_>>().len(),
        total_scopes: scopes.len(),
        attempted_scopes: scopes.len(),
        complete_scopes: scopes.len(),
    };
    let mut revision = document.revision;
    let mut chunks = changes.chunks(1000).peekable();
    while let Some(chunk) = chunks.next() {
        check()?;
        revision = store
            .apply_discovery_patch_for_policy(
                revision,
                context.following_revision,
                Some(context.policy_revision),
                DiscoveryPagePatch {
                    account_key: context.account_key.clone(),
                    authors: vec![],
                    records: chunk.to_vec(),
                    retain_authors: None,
                    last_check: chunks.peek().is_none().then(|| summary.clone()),
                },
            )
            .map_err(store_error)?;
        memory.snapshot = None;
        memory.context = None;
    }
    check()?;
    store
        .save_successful_scan(&context.account_key, summary)
        .map_err(store_error)?;
    Ok(Some(revision))
}
