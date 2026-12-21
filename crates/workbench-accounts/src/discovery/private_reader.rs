//! Dedicated read-only subprocess. One query at a time, with the desktop's
//! exact pagination, category and reviewed credit rules. No media requests.
use super::*;
use std::io::{BufRead, Write};
use workbench_credentials::{CredentialKind, StoredCredential};
use workbench_sources::{SourceSession, WorkbenchSources};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionFile {
    account_key: String,
    secret: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    pair: String,
    policy: AuthorQueryPolicy,
    query: String,
    page: u64,
}

struct Reader {
    backend: WorkbenchSources,
    credentials: HashMap<Source, (String, StoredCredential)>,
    sessions: HashMap<Source, SourceSession>,
    pair: String,
    cursor: Option<(AuthorQueryPolicy, String, Traversal)>,
}

fn eligible(policy: &AuthorQueryPolicy, work: &DiscoveryWork) -> bool {
    work.source == policy.source
        && !(work.source == workbench_storage::Source::Jm
            && work
                .tags
                .iter()
                .any(|tag| workbench_sources::is_jm_english_category(tag)))
        && policy.matches_work_credits(&work.work_id, &work.authors)
}

impl Reader {
    fn open(path: PathBuf) -> Option<Self> {
        let bytes = Zeroizing::new(std::fs::read(path).ok()?);
        let mut files: HashMap<Source, SessionFile> = serde_json::from_slice(&bytes).ok()?;
        let mut digest = Sha256::new();
        digest.update(b"discovery-pair-v1\0");
        let mut credentials = HashMap::new();
        for source in [Source::Jm, Source::Pica] {
            let file = files.remove(&source)?;
            digest.update(file.account_key.as_bytes());
            digest.update(b"\0");
            let kind = match source {
                Source::Jm => CredentialKind::SessionCookie,
                Source::Pica => CredentialKind::SessionToken,
            };
            let saved = StoredCredential::new("private-monitor", kind, file.secret).ok()?;
            credentials.insert(source, (file.account_key, saved));
        }
        Some(Self {
            backend: WorkbenchSources::new().ok()?,
            credentials,
            sessions: HashMap::new(),
            pair: format!("{:x}", digest.finalize()),
            cursor: None,
        })
    }

    async fn read(&mut self, request: Request) -> Option<serde_json::Value> {
        if self.pair != request.pair
            || !request.policy.queries.contains(&request.query)
            || author_query_error(&request.query).is_some()
            || !(1..=MAX_DISCOVERY_PAGES).contains(&request.page)
        {
            return None;
        }
        let source = match request.policy.source {
            workbench_storage::Source::Jm => Source::Jm,
            workbench_storage::Source::Pica => Source::Pica,
        };
        if request.page == 1 {
            self.cursor = Some((
                request.policy.clone(),
                request.query.clone(),
                Traversal::default(),
            ));
        }
        let (policy, query, traversal) = self.cursor.as_mut()?;
        if policy != &request.policy
            || query != &request.query
            || traversal.page + 1 != request.page
        {
            return None;
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = self.sessions.entry(source) {
            let (key, saved) = self.credentials.get(&source)?;
            let login = self.backend.restore(source, saved).await.ok()?;
            if crate::service::account_key(source, &login.account.account_id) != *key {
                return None;
            }
            slot.insert(login.session);
        }
        let session = self.sessions.get(&source)?;
        let page = self
            .backend
            .author(session, query, request.page)
            .await
            .ok()?;
        session.discard_cover_metadata().ok()?;
        if !page.issues.is_empty() || page.items.iter().any(|work| work.source != source) {
            return None;
        }
        let step = traversal.append(&page).ok()?;
        let mut ids = Vec::new();
        let mut works = Vec::new();
        for item in page.items.into_iter().skip(step.skipped_leading_work) {
            let mut work = discovery_work_from_source(item);
            if !work.is_valid() {
                return None;
            }
            ids.push(work.work_id.clone());
            if eligible(policy, &work) {
                work.favorite = None;
                works.push(work);
            }
        }
        Some(
            serde_json::json!({"ids":ids, "works":works, "total":page.total, "complete":step.complete}),
        )
    }
}

/// Invoked only by the dedicated native binary. Refuse live requests in CI.
pub async fn serve_private_pages(path: PathBuf) -> Option<()> {
    if std::env::var_os("GITHUB_ACTIONS").is_some() || std::env::var_os("CI").is_some() {
        return None;
    }
    let mut reader = Reader::open(path)?;
    let mut output = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.ok()?;
        if line.len() > 524_288 {
            return None;
        }
        let page = reader.read(serde_json::from_str(&line).ok()?).await?;
        serde_json::to_writer(&mut output, &page).ok()?;
        output.write_all(b"\n").ok()?;
        output.flush().ok()?;
    }
    Some(())
}
