use super::{devices::describe_result, now};
use laoda_harness::{Error, Input, Run, Status, Store};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

// Each home run has at most one tool call. A durable tool result is final,
// even if the process stops before the last response is formatted.
pub(super) fn reconcile(run: &mut Run, active: bool) -> bool {
    if matches!(
        run.status,
        Status::Ready | Status::Cancelled | Status::BudgetExceeded
    ) && let Some(Input::Result { output, .. }) = run.history.last()
    {
        run.status = Status::Completed(describe_result(output));
        return true;
    }
    if active {
        return false;
    }
    run.status = match &run.status {
        Status::Executing(call) => Status::NeedsReview(call.clone()),
        Status::Ready | Status::Approved(_) | Status::Waiting { .. } => Status::Cancelled,
        _ => return false,
    };
    true
}

#[derive(Clone)]
pub struct Database(Arc<Mutex<Connection>>);

impl Database {
    pub fn open(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let mut db = Connection::open(path)?;
        db.execute_batch("PRAGMA locking_mode=EXCLUSIVE; PRAGMA journal_mode=WAL;
            PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY, owner TEXT NOT NULL, rev INTEGER NOT NULL, data BLOB NOT NULL, updated INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS preferences(name TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS phones(owner TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS identity(id INTEGER PRIMARY KEY, cert BLOB NOT NULL, key BLOB NOT NULL);")?;
        let tx = db.transaction()?;
        // Never restart an interrupted model request or repeat an ambiguous device write.
        {
            let mut stmt = tx.prepare("SELECT data FROM runs")?;
            let rows = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
            for data in rows {
                let mut run: Run = serde_json::from_slice(&data?)?;
                if !reconcile(&mut run, false) {
                    continue;
                }
                run.revision += 1;
                tx.execute(
                    "UPDATE runs SET rev=?1,data=?2 WHERE id=?3",
                    params![run.revision, serde_json::to_vec(&run)?, run.scope.run_id],
                )?;
            }
        }
        tx.commit()?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    pub fn identity(&self) -> Result<(Vec<u8>, Vec<u8>), Box<dyn std::error::Error>> {
        let db = self.0.lock().map_err(|_| Error::Storage)?;
        if let Some(pair) = db
            .query_row("SELECT cert,key FROM identity WHERE id=1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
        {
            return Ok(pair);
        }
        let generated = rcgen::generate_simple_self_signed(vec!["laoda-hub.local".into()])?;
        let cert = generated.cert.der().to_vec();
        let key = generated.signing_key.serialize_der();
        db.execute("INSERT INTO identity VALUES(1,?,?)", params![cert, key])?;
        Ok((cert, key))
    }

    async fn query<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, Error> {
        let db = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let guard = db.lock().map_err(|_| Error::Storage)?;
            f(&guard).map_err(|_| Error::Storage)
        })
        .await
        .map_err(|_| Error::Storage)?
    }

    pub async fn selected_model(&self) -> Result<Option<String>, Error> {
        self.query(|db| {
            db.query_row(
                "SELECT value FROM preferences WHERE name='model'",
                [],
                |r| r.get(0),
            )
            .optional()
        })
        .await
    }

    pub async fn select_model(&self, model: String) -> Result<(), Error> {
        self.query(move |db| {
            db.execute(
                "INSERT OR REPLACE INTO preferences VALUES('model', ?)",
                [model],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn enroll(&self, owner: String) -> Result<(), Error> {
        self.query(move |db| {
            db.execute("INSERT INTO phones VALUES(?)", [owner])
                .map(|_| ())
        })
        .await
    }

    pub async fn paired(&self, owner: String) -> Result<bool, Error> {
        self.query(move |db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM phones WHERE owner=?)",
                [owner],
                |r| r.get(0),
            )
        })
        .await
    }

    pub async fn load(&self, owner: &str, id: &str) -> Result<Option<Run>, Error> {
        let args = [owner.to_owned(), id.to_owned()];
        let blob: Option<Vec<u8>> = self
            .query(move |db| {
                db.query_row(
                    "SELECT data FROM runs WHERE owner=? AND id=?",
                    args,
                    |row| row.get(0),
                )
                .optional()
            })
            .await?;
        blob.map(|b| serde_json::from_slice(&b).map_err(|_| Error::Storage))
            .transpose()
    }
}

#[async_trait::async_trait]
impl Store for Database {
    async fn commit(&self, expected: u64, next: &Run) -> Result<(), Error> {
        let bytes = serde_json::to_vec(next).map_err(|_| Error::Storage)?;
        let id = next.scope.run_id.clone();
        let owner = next.scope.user.clone();
        let revision = next.revision;
        let changed = self
            .query(move |db| {
                if expected == 0 {
                    db.execute(
                        "DELETE FROM runs WHERE updated < ?",
                        [now().saturating_sub(7 * 86400)],
                    )?;
                    db.execute(
                        "INSERT OR IGNORE INTO runs VALUES (?,?,?,?,?)",
                        params![id, owner, revision, bytes, now()],
                    )
                } else {
                    db.execute(
                        "UPDATE runs SET rev=?, data=?, updated=? WHERE id=? AND owner=? AND rev=?",
                        params![revision, bytes, now(), id, owner, expected],
                    )
                }
            })
            .await?;
        if changed == 1 {
            Ok(())
        } else {
            Err(Error::Conflict)
        }
    }
}
