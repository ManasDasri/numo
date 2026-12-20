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
    // Set when it's one of the user's own bots.
    #[serde(default)]
    pub look: Option<Look>,
    pub state: HelperState,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub enum HelperState {
    Waiting,
    Working,
    Done { quotes: usize },
    Failed(String),
}

// Which drawing and colour the app uses. Zero is Numo's own.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Look {
    pub shape: u8,
    pub color: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bot {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub look: Look,
    // Without one, the bot has only a private folder for files it makes.
    pub folder: Option<PathBuf>,
    pub latest: String,
    pub plan: Plan,
    pub session: Option<String>,
    pub ask_first: bool,
    pub updated: i64,
}

impl Bot {
    // Numo runs the team, and is always there.
    pub fn leads(&self) -> bool {
        self.id == 0
    }
}

// Each entry changes the database once. Add to the end, never edit.
const HISTORY: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS jobs (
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
    "ALTER TABLE jobs RENAME TO bots;
     ALTER TABLE bots RENAME COLUMN title TO latest;
     ALTER TABLE lines RENAME COLUMN job TO bot;
     ALTER TABLE bots ADD COLUMN name TEXT NOT NULL DEFAULT '';
     ALTER TABLE bots ADD COLUMN role TEXT NOT NULL DEFAULT '';
     ALTER TABLE bots ADD COLUMN shape INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE bots ADD COLUMN color INTEGER NOT NULL DEFAULT 0;
     UPDATE bots SET name = 'Bot ' || id, shape = 1 + id % 8, color = 1 + id % 9;
     INSERT INTO bots (id, name, folder, updated) VALUES (0, 'Numo', '', 0);",
];

pub struct Record {
    database: Mutex<Connection>,
}

impl Record {
    pub fn open(path: &Path) -> Result<Self> {
        let database = Connection::open(path)?;
        database.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        let version: usize =
            database.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? as usize;
        for (step, change) in HISTORY.iter().enumerate().skip(version) {
            let done = step + 1;
            database
                .execute_batch(&format!("BEGIN; {change} PRAGMA user_version = {done}; COMMIT;"))?;
        }
        Ok(Self { database: Mutex::new(database) })
    }

    pub fn create(&self, name: &str, role: &str, look: Look) -> Result<Bot> {
        let database = self.database.lock().unwrap();
        database.execute(
            "INSERT INTO bots (name, role, shape, color, folder, updated)
             VALUES (?1, ?2, ?3, ?4, '', ?5)",
            params![name, role, look.shape, look.color, now()],
        )?;
        let id = database.last_insert_rowid();
        drop(database);
        self.bot(id)
    }

    // Numo first, then whichever bot was busy last.
    pub fn bots(&self) -> Result<Vec<Bot>> {
        let database = self.database.lock().unwrap();
        let mut query = database.prepare(
            "SELECT id, name, role, shape, color, folder, latest, plan, session, ask_first, updated
             FROM bots ORDER BY id != 0, updated DESC, id DESC",
        )?;
        let bots = query.query_map([], |row| {
            Ok(Bot {
                id: row.get(0)?,
                name: row.get(1)?,
                role: row.get(2)?,
                look: Look { shape: row.get(3)?, color: row.get(4)? },
                folder: Some(row.get::<_, String>(5)?).filter(|f| !f.is_empty()).map(PathBuf::from),
                latest: row.get(6)?,
                plan: from_json(&row.get::<_, String>(7)?)?,
                session: row.get(8)?,
                ask_first: row.get(9)?,
                updated: row.get(10)?,
            })
        })?;
        bots.collect()
    }

    pub fn bot(&self, id: i64) -> Result<Bot> {
        let found = self.bots()?.into_iter().find(|bot| bot.id == id);
        found.ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    pub fn save(&self, bot: &mut Bot) -> Result<()> {
        bot.updated = now();
        let folder = bot.folder.as_ref().map(|folder| folder.to_string_lossy()).unwrap_or_default();
        self.database.lock().unwrap().execute(
            "UPDATE bots SET name = ?2, role = ?3, shape = ?4, color = ?5, folder = ?6, latest = ?7,
                 plan = ?8, session = ?9, ask_first = ?10, updated = ?11
             WHERE id = ?1",
            params![
                bot.id,
                bot.name,
                bot.role,
                bot.look.shape,
                bot.look.color,
                folder,
                bot.latest,
                json(&bot.plan),
                bot.session,
                bot.ask_first,
                bot.updated,
            ],
        )?;
        Ok(())
    }

    // Forgets the bot. The files it worked on are never touched.
    pub fn forget(&self, id: i64) -> Result<()> {
        self.database.lock().unwrap().execute("DELETE FROM bots WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn lines(&self, bot: i64) -> Result<Vec<Line>> {
        let database = self.database.lock().unwrap();
        let mut query =
            database.prepare("SELECT body FROM lines WHERE bot = ?1 ORDER BY position")?;
        let lines = query.query_map([bot], |row| from_json(&row.get::<_, String>(0)?))?;
        lines.collect()
    }

    pub fn save_line(&self, bot: i64, position: usize, line: &Line) -> Result<()> {
        self.database.lock().unwrap().execute(
            "INSERT INTO lines (bot, position, body) VALUES (?1, ?2, ?3)
             ON CONFLICT (bot, position) DO UPDATE SET body = excluded.body",
            params![bot, position as i64, json(line)],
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

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::tests::scratch;

    #[test]
    fn a_bot_survives_a_restart() {
        let base = scratch("record");
        let path = base.join("numo.db");
        let (id, saved) = {
            let record = Record::open(&path).unwrap();
            let look = Look { shape: 3, color: 4 };
            let mut bot = record.create("Receipts", "Sorts receipts", look).unwrap();
            assert!(bot.ask_first && !bot.leads() && bot.folder.is_none() && bot.look == look);
            bot.folder = Some("/Receipts".into());
            bot.plan.steps.push(Step { title: "Read them".into(), status: Status::Doing });
            bot.plan.facts.push("Totals are in USD".into());
            bot.session = Some("abc".into());
            record.save(&mut bot).unwrap();
            record.save_line(bot.id, 0, &Line::Ask("Sort these".into())).unwrap();
            record.save_line(bot.id, 1, &Line::Reply("Wor".into())).unwrap();
            record.save_line(bot.id, 1, &Line::Reply("Working".into())).unwrap();
            (bot.id, bot)
        };
        let record = Record::open(&path).unwrap();
        assert_eq!(record.bot(id).unwrap(), saved);
        let lines = vec![Line::Ask("Sort these".into()), Line::Reply("Working".into())];
        assert_eq!(record.lines(id).unwrap(), lines);
        assert!(record.bots().unwrap()[0].leads(), "Numo comes first");
        record.forget(id).unwrap();
        assert_eq!(record.bots().unwrap().len(), 1);
        assert!(record.lines(id).unwrap().is_empty());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn jobs_from_the_first_version_become_bots() {
        let base = scratch("upgrade");
        let path = base.join("numo.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(HISTORY[0]).unwrap();
        old.execute_batch(
            "INSERT INTO jobs (id, folder, title, updated) VALUES (1, '/Receipts', 'Sort', 5);
             INSERT INTO lines VALUES (1, 0, '{\"Ask\":\"Sort these\"}');",
        )
        .unwrap();
        drop(old);
        for _ in 0..2 {
            let record = Record::open(&path).unwrap();
            let bots = record.bots().unwrap();
            assert_eq!(bots.len(), 2);
            assert_eq!((bots[0].name.as_str(), bots[1].name.as_str()), ("Numo", "Bot 1"));
            assert_eq!(bots[1].folder.as_deref(), Some(Path::new("/Receipts")));
            assert_eq!(record.lines(1).unwrap(), vec![Line::Ask("Sort these".into())]);
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
