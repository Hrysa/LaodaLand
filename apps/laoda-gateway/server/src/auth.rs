use anyhow::{Context, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};

pub const ADMIN: &str = "admin";
pub const MAX_AGE: u64 = 86400;
const LIMIT: usize = 8192;
pub const BUSY: &str = "请求过于频繁，请稍后再试";
const INVALID: &str = "用户名或密码错误，或账号已停用";
const FAILED: &str = "账号操作失败";
type Result<T> = std::result::Result<T, &'static str>;

pub struct Auth {
    initial_password: Option<std::path::PathBuf>,
    store: Mutex<Store>,
    workers: Arc<Semaphore>,
    dummy: String,
}

struct Store {
    db: Connection,
    attempts: HashMap<IpAddr, (Instant, u32)>,
    sessions: HashMap<String, Session>,
    flows: HashMap<String, Flow>,
    grants: HashMap<String, Grant>,
}

struct Session {
    lifetime: watch::Sender<()>,
    user: String,
    expires: Instant,
}
/// Holding a receiver cannot prolong the parent login. Removing the session
/// drops its only sender, waking any in-flight proxy tasks.
#[derive(Clone)]
pub struct Access {
    pub user: String,
    pub parent: String,
    revoked: watch::Receiver<()>,
    expires: Instant,
}
impl Access {
    pub async fn ended(mut self) {
        tokio::select! { _=self.revoked.changed()=>{}, _=tokio::time::sleep_until(self.expires.into())=>{} }
    }
    pub async fn run(self, work: impl Future<Output = ()>) {
        tokio::select! {
            biased;
            _ = self.ended() => {},
            _ = work => {},
        }
    }
}

struct Flow {
    host: String,
    path: String,
    nonce: String,
    expires: Instant,
    // Present only after the central login has exchanged the flow for a one-time code.
    parent: Option<String>,
}
struct Grant {
    parent: String,
    host: String,
}

#[derive(Serialize)]
pub struct Account {
    name: String,
    enabled: bool,
    sessions: usize,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Create { name: String, password: String },
    Reset { name: String, password: String },
    Enable { name: String, enabled: bool },
    Delete { name: String },
    Change { current: String, password: String },
}

fn session_digest(sid: &str) -> Vec<u8> {
    ring::digest::digest(&ring::digest::SHA256, sid.as_bytes())
        .as_ref()
        .to_vec()
}
fn token() -> String {
    format!(
        "{:032x}{:032x}",
        rand::random::<u128>(),
        rand::random::<u128>()
    )
}

fn hash(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>())?;
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

fn verify(password: &str, encoded: &str) -> bool {
    PasswordHash::new(encoded).is_ok_and(|ph| {
        Argon2::default()
            .verify_password(password.as_bytes(), &ph)
            .is_ok()
    })
}

fn validate_password(password: &str) -> Result<()> {
    if password.chars().count() < 12 || password.len() > 256 || password.trim().is_empty() {
        Err("密码至少 12 个字符，最多 256 字节")
    } else {
        Ok(())
    }
}

impl Store {
    fn user(&self, sid: &str) -> Option<&str> {
        self.sessions
            .get(sid)
            .filter(|s| s.expires > Instant::now())
            .map(|s| s.user.as_str())
    }
    fn credential(&self, name: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                "SELECT hash FROM accounts WHERE name=?1 AND enabled=1",
                [name],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| FAILED)
    }
    fn prune(&mut self) {
        let now = Instant::now();
        self.sessions.retain(|_, s| s.expires > now);
        self.grants
            .retain(|_, g| self.sessions.contains_key(&g.parent));
        self.flows.retain(|_, f| {
            f.expires > now
                && f.parent
                    .as_ref()
                    .is_none_or(|s| self.sessions.contains_key(s))
        });
        self.attempts.retain(|_, (until, _)| *until > now);
    }
    fn rate_limit(&mut self, ip: IpAddr) -> Result<()> {
        self.prune();
        if self.attempts.len() >= LIMIT && !self.attempts.contains_key(&ip) {
            return Err(BUSY);
        }
        let (_, count) = self
            .attempts
            .entry(ip)
            .or_insert_with(|| (Instant::now() + Duration::from_secs(60), 0));
        if *count >= 10 {
            return Err(BUSY);
        }
        *count += 1;
        Ok(())
    }
}

impl Auth {
    pub(crate) fn with_initial_password(mut self, path: Option<std::path::PathBuf>) -> Self {
        self.initial_password = path;
        self
    }

    pub fn open(path: &Path, bootstrap: Option<String>) -> anyhow::Result<Option<Self>> {
        if !path.try_exists()? && bootstrap.is_none() {
            return Ok(None);
        }
        let db = Connection::open(path).context("opening gateway accounts database")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS accounts(
            name TEXT PRIMARY KEY NOT NULL,
            hash TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1
        );
        CREATE TABLE IF NOT EXISTS logins(digest BLOB PRIMARY KEY, user TEXT NOT NULL, expires INTEGER NOT NULL);
        CREATE TRIGGER IF NOT EXISTS revoke_changed AFTER UPDATE ON accounts BEGIN DELETE FROM logins WHERE user=OLD.name; END;
        CREATE TRIGGER IF NOT EXISTS revoke_deleted AFTER DELETE ON accounts BEGIN DELETE FROM logins WHERE user=OLD.name; END;
        DELETE FROM logins WHERE expires<=unixepoch();",
        )?;
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE name='admin')",
            [],
            |row| row.get::<_, bool>(0),
        )? {
            let password =
                bootstrap.context("set LAODA_GATEWAY_ADMIN_PASSWORD to initialize admin")?;
            ensure!(
                validate_password(&password).is_ok(),
                "admin password must have at least 12 characters and at most 256 bytes"
            );
            db.execute(
                "INSERT INTO accounts(name,hash) VALUES('admin',?1)",
                [hash(&password)?],
            )?;
        }
        // Use the same amount of password hashing work for unknown and disabled accounts.
        let dummy = hash(&token())?;
        Ok(Some(Self {
            initial_password: None,
            dummy,
            workers: Arc::new(Semaphore::new(4)),
            store: Mutex::new(Store {
                db,
                attempts: HashMap::new(),
                sessions: HashMap::new(),
                flows: HashMap::new(),
                grants: HashMap::new(),
            }),
        }))
    }

    async fn work<T: Send + 'static>(&self, op: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        let permit = self.workers.clone().try_acquire_owned().map_err(|_| BUSY)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            op()
        })
        .await
        .map_err(|_| FAILED)
    }

    pub async fn login(&self, ip: IpAddr, name: String, password: String) -> Result<String> {
        let saved = {
            let mut store = self.store.lock().unwrap();
            store.rate_limit(ip)?;
            store.credential(&name)?
        };
        let encoded = saved.clone().unwrap_or_else(|| self.dummy.clone());
        if !self.work(move || verify(&password, &encoded)).await? || saved.is_none() {
            return Err(INVALID);
        }
        let mut store = self.store.lock().unwrap();
        if store.credential(&name)? != saved {
            return Err(INVALID);
        }
        if store.sessions.len() >= LIMIT {
            return Err(BUSY);
        }
        store.attempts.remove(&ip);
        let sid = token();
        store
            .db
            .execute("DELETE FROM logins WHERE expires<=unixepoch()", [])
            .map_err(|_| FAILED)?;
        let added=store.db.execute("INSERT INTO logins SELECT ?1,?2,unixepoch()+?3 WHERE (SELECT count(*) FROM logins) < ?4",params![session_digest(&sid),name,MAX_AGE,LIMIT]).map_err(|_|FAILED)?;
        if added == 0 {
            return Err(BUSY);
        }
        store.sessions.insert(
            sid.clone(),
            Session {
                user: name,
                lifetime: watch::channel(()).0,
                expires: Instant::now() + Duration::from_secs(MAX_AGE),
            },
        );
        Ok(sid)
    }

    // A restart forgets per-host grants. Only the dashboard can redeem its
    // original host-only cookie, and must issue a fresh grant for each host.
    pub fn restore(&self, sid: &str) {
        if sid.len() != 64 || !sid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return;
        }
        let mut store = self.store.lock().unwrap();
        if store.sessions.contains_key(sid) {
            return;
        }
        let Ok((user,ttl))=store.db.query_row("SELECT user, expires-unixepoch() FROM logins JOIN accounts ON name=user WHERE digest=?1 AND enabled=1 AND expires>unixepoch()",[session_digest(sid)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,u64>(1)?))) else{return;};
        store.prune();
        if ttl <= MAX_AGE && store.sessions.len() < LIMIT {
            store.sessions.insert(
                sid.into(),
                Session {
                    user,
                    lifetime: watch::channel(()).0,
                    expires: Instant::now() + Duration::from_secs(ttl),
                },
            );
        }
    }
    pub fn logout(&self, sid: &str) -> Result<()> {
        let mut store = self.store.lock().unwrap();
        store
            .db
            .execute("DELETE FROM logins WHERE digest=?1", [session_digest(sid)])
            .map_err(|_| FAILED)?;
        store.sessions.remove(sid);
        store.prune();
        Ok(())
    }

    pub fn user(&self, sid: &str) -> Option<String> {
        self.store.lock().unwrap().user(sid).map(str::to_owned)
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut store = self.store.lock().unwrap();
        store.prune();
        let mut query = store
            .db
            .prepare("SELECT name,enabled,(SELECT count(*) FROM logins WHERE user=name AND expires>unixepoch()) FROM accounts ORDER BY name='admin' DESC, name")
            .map_err(|_| FAILED)?;
        let rows = query
            .query_map([], |row| {
                let name: String = row.get(0)?;
                let sessions = row.get(2)?;
                Ok(Account {
                    name,
                    enabled: row.get(1)?,
                    sessions,
                })
            })
            .map_err(|_| FAILED)?;
        rows.collect::<rusqlite::Result<_>>().map_err(|_| FAILED)
    }

    pub async fn update(&self, sid: &str, ip: IpAddr, action: Action) -> Result<()> {
        let caller = self.user(sid).ok_or("请重新登录")?;
        let is_self = matches!(action, Action::Change { .. });
        if !is_self && caller != ADMIN {
            return Err("需要管理员权限");
        }
        let name = match &action {
            Action::Change { .. } => caller.as_str(),
            Action::Create { name, .. }
            | Action::Reset { name, .. }
            | Action::Enable { name, .. }
            | Action::Delete { name } => name,
        };
        if !is_self && name == ADMIN {
            return Err("请在个人设置中修改管理员密码");
        }
        if !(1..=48).contains(&name.len())
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-@".contains(&b))
        {
            return Err("账号支持 1–48 位英文字母、数字及 _ . - @");
        }
        let previous = if let Action::Change { .. } = action {
            let mut store = self.store.lock().unwrap();
            store.rate_limit(ip)?;
            Some(store.credential(name)?.ok_or(INVALID)?)
        } else {
            None
        };
        let encoded = match &action {
            Action::Change { password, .. }
            | Action::Reset { password, .. }
            | Action::Create { password, .. } => {
                validate_password(password)?;
                let password = password.clone();
                let current = if let Action::Change { current, .. } = &action {
                    Some(current.clone())
                } else {
                    None
                };
                let old = previous.clone();
                self.work(move || {
                    if let (Some(current), Some(old)) = (current, old)
                        && !verify(&current, &old)
                    {
                        return Err("当前密码不正确");
                    }
                    hash(&password).map_err(|_| FAILED)
                })
                .await??
            }
            _ => String::new(),
        };
        let mut store = self.store.lock().unwrap();
        if store.user(sid) != Some(caller.as_str())
            || (is_self && store.credential(name)? != previous)
        {
            return Err("请重新登录");
        }
        let changed = match action {
            Action::Create { .. } => store.db.execute(
                "INSERT OR IGNORE INTO accounts(name,hash) VALUES(?1,?2)",
                params![name, encoded],
            ),
            Action::Change { .. } | Action::Reset { .. } => store.db.execute(
                "UPDATE accounts SET hash=?2 WHERE name=?1",
                params![name, encoded],
            ),
            Action::Enable { enabled, .. } => store.db.execute(
                "UPDATE accounts SET enabled=?2 WHERE name=?1",
                params![name, enabled],
            ),
            Action::Delete { .. } => store
                .db
                .execute("DELETE FROM accounts WHERE name=?1", [name]),
        }
        .map_err(|_| FAILED)?;
        if changed == 0 {
            return Err("账号已存在或已被删除");
        }
        if name == "admin"
            && matches!(action, Action::Change { .. } | Action::Reset { .. })
            && let Some(path) = &self.initial_password
            && let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, path=%path.display(), "初始密码文件未能删除，请在本机清理");
        }
        store.sessions.retain(|_, s| s.user != name);
        store.prune();
        Ok(())
    }

    pub fn start(&self, host: &str, path: &str) -> Result<(String, String)> {
        let mut store = self.store.lock().unwrap();
        store.prune();
        if store.flows.len() >= LIMIT || path.len() > 4096 {
            return Err(BUSY);
        }
        let (flow, nonce) = (token(), token());
        store.flows.insert(
            flow.clone(),
            Flow {
                host: host.into(),
                path: path.into(),
                nonce: nonce.clone(),
                expires: Instant::now() + Duration::from_secs(600),
                parent: None,
            },
        );
        Ok((flow, nonce))
    }

    pub fn authorize(&self, flow: &str, sid: &str) -> Option<(String, String)> {
        let mut store = self.store.lock().unwrap();
        store.user(sid)?;
        let item = store.flows.get(flow)?;
        if item.parent.is_some() || item.expires <= Instant::now() {
            return None;
        }
        let mut item = store.flows.remove(flow)?;
        let code = token();
        item.parent = Some(sid.into());
        item.expires = Instant::now() + Duration::from_secs(60);
        let host = item.host.clone();
        store.flows.insert(code.clone(), item);
        Some((host, code))
    }

    pub fn accept(&self, host: &str, code: &str, nonce: &str) -> Option<(String, String)> {
        let mut store = self.store.lock().unwrap();
        store.prune();
        if store.grants.len() >= LIMIT {
            return None;
        }
        let item = store.flows.get(code)?;
        if item.host != host || item.nonce != nonce || item.parent.is_none() {
            return None;
        }
        let item = store.flows.remove(code)?;
        let key = token();
        store.grants.insert(
            key.clone(),
            Grant {
                parent: item.parent?,
                host: host.into(),
            },
        );
        Some((key, item.path))
    }

    pub fn primary_access(&self, sid: &str) -> Option<Access> {
        self.restore(sid);
        let store = self.store.lock().unwrap();
        let session = store
            .sessions
            .get(sid)
            .filter(|s| s.expires > Instant::now())?;
        Some(Access {
            user: session.user.clone(),
            parent: sid.into(),
            revoked: session.lifetime.subscribe(),
            expires: session.expires,
        })
    }
    pub fn access(&self, host: &str, key: &str) -> Option<Access> {
        let store = self.store.lock().unwrap();
        let grant = store.grants.get(key).filter(|g| g.host == host)?;
        let session = store
            .sessions
            .get(&grant.parent)
            .filter(|s| s.expires > Instant::now())?;
        Some(Access {
            user: session.user.clone(),
            parent: grant.parent.clone(),
            revoked: session.lifetime.subscribe(),
            expires: session.expires,
        })
    }
}
