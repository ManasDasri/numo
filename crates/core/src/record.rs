use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, Result, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::changes::{Batch, Change};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Plan {
    pub goal: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub facts: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Step {
    pub title: String,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Todo,
    Doing,
    Done,
    Dropped,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub enum Line {
    Ask(String),
    Reply(String),
    Note(String),
    Helpers(Vec<Helper>),
    Card { card: Card, answer: Option<String> },
    Changed(Batch),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub enum Card {
    Question { text: String, choices: Vec<String> },
    Changes { summary: String, changes: Vec<Change> },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Helper {
    pub name: String,
    pub state: HelperState,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub enum HelperState {
    Waiting,
    Working,
    Done { quotes: usize },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct JobInfo {
    pub id: i64,
    pub folder: PathBuf,
    pub title: String,
    pub plan: Plan,
    pub session: Option<String>,
    pub ask_first: bool,
    pub updated: i64,
}

pub struct Record {
    database: Mutex<Connection>,
}

impl Record {
    pub fn open(path: &Path) -> Result<Self> {
        let database = Connection::open(path)?;
        database.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS jobs (
                 id INTEGER PRIMARY KEY,
                 folder TEXT NOT NULL,
                 title TEXT NOT NULL DEFAULT '',
                 plan TEXT NOT NULL DEFAULT '{\"goal\":\"\",\"steps\":[]}',
                 session TEXT,
                 ask_first INTEGER NOT NULL DEFAULT 1,
                 updated INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS lines (
                 job INTEGER NOT NULL REFERENCES jobs ON DELETE CASCADE,
                 position INTEGER NOT NULL,
                 body TEXT NOT NULL,
                 PRIMARY KEY (job, position)
             );",
        )?;
        Ok(Self { database: Mutex::new(database) })
    }

    pub fn create(&self, folder: &Path) -> Result<i64> {
        let database = self.database.lock().unwrap();
        database.execute(
            "INSERT INTO jobs (folder, updated) VALUES (?1, ?2)",
            params![folder.to_string_lossy(), now()],
        )?;
        Ok(database.last_insert_rowid())
    }

    pub fn jobs(&self) -> Result<Vec<JobInfo>> {
        let database = self.database.lock().unwrap();
        let mut query = database.prepare(
            "SELECT id, folder, title, plan, session, ask_first, updated FROM jobs
             ORDER BY updated DESC, id DESC",
        )?;
        let jobs = query.query_map([], |row| {
            Ok(JobInfo {
                id: row.get(0)?,
                folder: PathBuf::from(row.get::<_, String>(1)?),
                title: row.get(2)?,
                plan: from_json(&row.get::<_, String>(3)?)?,
                session: row.get(4)?,
                ask_first: row.get(5)?,
                updated: row.get(6)?,
            })
        })?;
        jobs.collect()
    }

    pub fn job(&self, id: i64) -> Result<JobInfo> {
        let found = self.jobs()?.into_iter().find(|job| job.id == id);
        found.ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    pub fn save(&self, job: &JobInfo) -> Result<()> {
        self.database.lock().unwrap().execute(
            "UPDATE jobs SET title = ?2, plan = ?3, session = ?4, ask_first = ?5, updated = ?6
             WHERE id = ?1",
            params![job.id, job.title, json(&job.plan), job.session, job.ask_first, now()],
        )?;
        Ok(())
    }

    // Forgets the job. The files it worked on are never touched.
    pub fn forget(&self, id: i64) -> Result<()> {
        self.database.lock().unwrap().execute("DELETE FROM jobs WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn lines(&self, job: i64) -> Result<Vec<Line>> {
        let database = self.database.lock().unwrap();
        let mut query =
            database.prepare("SELECT body FROM lines WHERE job = ?1 ORDER BY position")?;
        let lines = query.query_map([job], |row| from_json(&row.get::<_, String>(0)?))?;
        lines.collect()
    }

    pub fn save_line(&self, job: i64, position: usize, line: &Line) -> Result<()> {
        self.database.lock().unwrap().execute(
            "INSERT INTO lines (job, position, body) VALUES (?1, ?2, ?3)
             ON CONFLICT (job, position) DO UPDATE SET body = excluded.body",
            params![job, position as i64, json(line)],
        )?;
        Ok(())
    }
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("records always serialize")
}

fn from_json<T: DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error.into())
    })
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::tests::scratch;

    #[test]
    fn a_job_survives_a_restart() {
        let base = scratch("record");
        let path = base.join("numo.db");
        let (id, saved) = {
            let record = Record::open(&path).unwrap();
            let id = record.create(Path::new("/Receipts")).unwrap();
            let mut job = record.job(id).unwrap();
            assert!(job.ask_first);
            job.title = "March receipts".into();
            job.plan.steps.push(Step { title: "Read them".into(), status: Status::Doing });
            job.plan.facts.push("Totals are in USD".into());
            job.session = Some("abc".into());
            record.save(&job).unwrap();
            record.save_line(id, 0, &Line::Ask("Sort these".into())).unwrap();
            record.save_line(id, 1, &Line::Reply("Wor".into())).unwrap();
            record.save_line(id, 1, &Line::Reply("Working".into())).unwrap();
            (id, record.job(id).unwrap())
        };
        let record = Record::open(&path).unwrap();
        assert_eq!(record.job(id).unwrap(), saved);
        let lines = vec![Line::Ask("Sort these".into()), Line::Reply("Working".into())];
        assert_eq!(record.lines(id).unwrap(), lines);
        record.forget(id).unwrap();
        assert!(record.jobs().unwrap().is_empty() && record.lines(id).unwrap().is_empty());
        std::fs::remove_dir_all(base).unwrap();
    }
}
