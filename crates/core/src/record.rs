use std::{
    fs::{self, File},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, ErrorCode, OptionalExtension, Result, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    assignment::{Assignment, AssignmentState, NewAssignment},
    changes::{Batch, Change},
    claude_code::Limit,
};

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
    // A bot kept something for later chats. The user can see it, change it or forget it.
    Remembered { id: i64, text: String },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub enum Card {
    Question { text: String, choices: Vec<String> },
    Changes { summary: String, changes: Vec<Change> },
    NewBot { draft: Box<Bot>, reason: String },
}

impl Card {
    pub fn waits(&self) -> bool {
        !matches!(self, Self::NewBot { .. })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Helper {
    pub name: String,
    #[serde(skip)]
    pub assignment_id: Option<i64>,
    // Only live assignments point to a sidebar row.
    #[serde(skip)]
    pub bot_id: Option<i64>,
    #[serde(skip)]
    pub task: String,
    #[serde(default)]
    pub look: Option<Look>,
    pub state: HelperState,
    // What it thinks with, and why, such as "Haiku, for a quick task".
    #[serde(default)]
    pub ran_on: String,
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

impl Look {
    pub const SHAPES: u8 = 12;
    pub const COLORS: u8 = 10;
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Bot {
    pub id: i64,
    pub name: String,
    pub role: String,
    // How it talks and what it cares about, like OpenClaw's SOUL.md.
    pub soul: String,
    pub skills: Vec<String>,
    pub look: Look,
    // Claude unless it's ChatGPT. An empty model means the provider's own choice.
    pub provider: String,
    pub model: String,
    pub effort: String,
    // Without one, the bot has only a private folder for files it makes.
    pub folder: Option<PathBuf>,
    // More folders the user let it use.
    pub more_folders: Vec<PathBuf>,
    pub latest: String,
    pub plan: Plan,
    pub ask_first: bool,
    pub updated: i64,
}

// Each entry changes the database once. Add to the end, never edit.
const HISTORY: [&str; 14] = [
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
    "ALTER TABLE bots DROP COLUMN session;
     CREATE TABLE backups (
         bot INTEGER NOT NULL REFERENCES bots ON DELETE CASCADE,
         line INTEGER NOT NULL,
         number INTEGER NOT NULL,
         body BLOB NOT NULL,
         PRIMARY KEY (bot, line, number)
     );",
    "ALTER TABLE bots ADD COLUMN leads INTEGER NOT NULL DEFAULT 0;
     UPDATE bots SET leads = (id = 0);",
    "ALTER TABLE bots ADD COLUMN soul TEXT NOT NULL DEFAULT '';
     ALTER TABLE bots ADD COLUMN skills TEXT NOT NULL DEFAULT '[]';
     UPDATE bots SET soul = 'Calm and direct. Says what it found before what it did. Likes small changes and clear names, and says so when it isn''t sure.' WHERE id = 0;",
    "ALTER TABLE bots ADD COLUMN model TEXT NOT NULL DEFAULT '';
     ALTER TABLE bots ADD COLUMN effort TEXT NOT NULL DEFAULT '';",
    "ALTER TABLE bots ADD COLUMN provider TEXT NOT NULL DEFAULT 'claude';",
    "CREATE TABLE usage (provider TEXT PRIMARY KEY, limits TEXT NOT NULL);",
    "CREATE TABLE journal (
         bot INTEGER PRIMARY KEY REFERENCES bots ON DELETE CASCADE,
         line INTEGER NOT NULL,
         body TEXT NOT NULL
     );",
    "CREATE TABLE routes (kind TEXT PRIMARY KEY, provider TEXT NOT NULL, model TEXT NOT NULL, effort TEXT NOT NULL);",
    "CREATE TABLE memories (
         id INTEGER PRIMARY KEY AUTOINCREMENT,
         text TEXT NOT NULL,
         bot INTEGER REFERENCES bots ON DELETE CASCADE,
         folder TEXT,
         saved_by TEXT NOT NULL,
         by_bot INTEGER,
         made INTEGER NOT NULL
     );",
    "ALTER TABLE bots ADD COLUMN more_folders TEXT NOT NULL DEFAULT '[]';",
    "CREATE TABLE assignments (
         id INTEGER PRIMARY KEY,
         parent INTEGER,
         from_bot INTEGER NOT NULL,
         to_bot INTEGER,
         brief TEXT NOT NULL,
         state TEXT NOT NULL,
         provider TEXT NOT NULL,
         model TEXT NOT NULL,
         effort TEXT NOT NULL,
         created INTEGER NOT NULL,
         updated INTEGER NOT NULL,
         result TEXT,
         failure TEXT
     );",
    "ALTER TABLE assignments ADD COLUMN helper TEXT NOT NULL DEFAULT '';",
];

// Kinds of task the main bot hands out, each of which the user can send to its own AI.
pub const KINDS: [(&str, &str); 3] =
    [("quick", "Quick tasks"), ("research", "Research"), ("code", "Code")];

// The AI a kind of task goes to. Without one, a helper thinks with the AI of the bot that asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Route {
    pub provider: String,
    pub model: String,
    pub effort: String,
}

// Something a bot keeps from one chat to the next, who it's for, and who kept it when.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub id: i64,
    pub text: String,
    pub about: About,
    pub saved_by: String,
    // The bot that kept it, or None once the user has written it.
    pub by: Option<i64>,
    pub made: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum About {
    Everyone,
    Bot(i64),
    Folder(PathBuf),
}

impl Memory {
    // Whether this bot is told it.
    pub fn for_bot(&self, bot: &Bot) -> bool {
        match &self.about {
            About::Everyone => true,
            About::Bot(id) => *id == bot.id,
            About::Folder(folder) => bot.folder.as_ref() == Some(folder),
        }
    }
}
// What an unencrypted database starts with.
const PLAIN: &[u8] = b"SQLite format 3\0";

pub struct Record {
    database: Mutex<Connection>,
}

impl Record {
    // The key is 64 hex digits, and lives in the Mac's keychain.
    pub fn open(path: &Path, key: &str) -> io::Result<Self> {
        if is_plain(path)? {
            encrypt(path, key).map_err(io::Error::other)?;
        }
        Self::unlock(path, key).map_err(|error| match error.sqlite_error_code() {
            Some(ErrorCode::NotADatabase) => {
                io::Error::other("the key in your keychain doesn't fit them")
            }
            _ => io::Error::other(error),
        })
    }

    fn unlock(path: &Path, key: &str) -> Result<Self> {
        let database = Connection::open(path)?;
        database.execute_batch(&format!(
            "PRAGMA key = \"x'{key}'\";
             PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;"
        ))?;
        let version: usize =
            database.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? as usize;
        for (step, change) in HISTORY.iter().enumerate().skip(version) {
            let done = step + 1;
            database
                .execute_batch(&format!("BEGIN; {change} PRAGMA user_version = {done}; COMMIT;"))?;
        }
        Ok(Self { database: Mutex::new(database) })
    }

    // Takes what the user chose for the new bot, and gives it a number.
    pub fn create(&self, new: &Bot) -> Result<Bot> {
        let database = self.database.lock().unwrap();
        database.execute(
            "INSERT INTO bots (name, role, soul, skills, shape, color, model, effort, provider, folder,
                 updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, '', ?10)",
            params![
                new.name,
                new.role,
                new.soul,
                json(&new.skills),
                new.look.shape,
                new.look.color,
                new.model,
                new.effort,
                new.provider,
                now()
            ],
        )?;
        let id = database.last_insert_rowid();
        drop(database);
        self.bot(id)
    }

    // The main bot first, then whichever was busy last.
    pub fn bots(&self) -> Result<Vec<Bot>> {
        let database = self.database.lock().unwrap();
        let mut query = database.prepare(
            "SELECT id, name, role, soul, shape, color, folder, latest, plan, ask_first, updated, skills,
                 model, effort, provider, more_folders
             FROM bots ORDER BY leads DESC, updated DESC, id DESC",
        )?;
        let bots = query.query_map([], |row| {
            Ok(Bot {
                id: row.get(0)?,
                name: row.get(1)?,
                role: row.get(2)?,
                soul: row.get(3)?,
                look: Look { shape: row.get(4)?, color: row.get(5)? },
                folder: Some(row.get::<_, String>(6)?).filter(|f| !f.is_empty()).map(PathBuf::from),
                latest: row.get(7)?,
                plan: from_json(&row.get::<_, String>(8)?)?,
                ask_first: row.get(9)?,
                updated: row.get(10)?,
                skills: from_json(&row.get::<_, String>(11)?)?,
                model: row.get(12)?,
                effort: row.get(13)?,
                provider: row.get(14)?,
                more_folders: from_json(&row.get::<_, String>(15)?)?,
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
            "UPDATE bots SET name = ?2, role = ?3, soul = ?4, shape = ?5, color = ?6, folder = ?7,
                 latest = ?8, plan = ?9, ask_first = ?10, updated = ?11, skills = ?12, model = ?13,
                 effort = ?14, provider = ?15, more_folders = ?16
             WHERE id = ?1",
            params![
                bot.id,
                bot.name,
                bot.role,
                bot.soul,
                bot.look.shape,
                bot.look.color,
                folder,
                bot.latest,
                json(&bot.plan),
                bot.ask_first,
                bot.updated,
                json(&bot.skills),
                bot.model,
                bot.effort,
                bot.provider,
                json(&bot.more_folders),
            ],
        )?;
        Ok(())
    }

    // The main bot, which can bring in the others. It's Numo until the user picks another.
    pub fn save_usage(&self, provider: &str, limits: &[Limit]) -> Result<()> {
        let database = self.database.lock().unwrap();
        database.execute(
            "INSERT OR REPLACE INTO usage (provider, limits) VALUES (?1, ?2)",
            params![provider, json(&limits)],
        )?;
        Ok(())
    }

    // Each provider's limits as last heard, Claude first.
    pub fn usage(&self) -> Result<Vec<(String, Vec<Limit>)>> {
        let database = self.database.lock().unwrap();
        let mut query =
            database.prepare("SELECT provider, limits FROM usage ORDER BY provider = 'chatgpt'")?;
        let rows =
            query.query_map([], |row| Ok((row.get(0)?, from_json(&row.get::<_, String>(1)?)?)))?;
        rows.collect()
    }

    pub fn remember(&self, text: &str, about: &About, by: &Bot) -> Result<i64> {
        let (bot, folder) = place(about);
        let database = self.database.lock().unwrap();
        database.execute(
            "INSERT INTO memories (text, bot, folder, saved_by, by_bot, made) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![text, bot, folder, by.name, by.id, now()],
        )?;
        Ok(database.last_insert_rowid())
    }

    // Every memory, newest first.
    pub fn memories(&self) -> Result<Vec<Memory>> {
        let database = self.database.lock().unwrap();
        let mut query = database.prepare(
            "SELECT id, text, bot, folder, saved_by, by_bot, made FROM memories ORDER BY made DESC, id DESC",
        )?;
        let rows = query.query_map([], |row| {
            let (bot, folder): (Option<i64>, Option<String>) = (row.get(2)?, row.get(3)?);
            let about = match (bot, folder) {
                (Some(bot), _) => About::Bot(bot),
                (_, Some(folder)) => About::Folder(folder.into()),
                _ => About::Everyone,
            };
            Ok(Memory {
                id: row.get(0)?,
                text: row.get(1)?,
                about,
                saved_by: row.get(4)?,
                by: row.get(5)?,
                made: row.get(6)?,
            })
        })?;
        rows.collect()
    }

    // The user's own wording, so it's theirs from now on.
    pub fn change_memory(&self, id: i64, text: &str, about: &About) -> Result<()> {
        let (bot, folder) = place(about);
        self.database.lock().unwrap().execute(
            "UPDATE memories SET text = ?2, bot = ?3, folder = ?4, saved_by = 'You', by_bot = NULL WHERE id = ?1",
            params![id, text, bot, folder],
        )?;
        Ok(())
    }

    pub fn forget_memory(&self, id: i64) -> Result<()> {
        self.database.lock().unwrap().execute("DELETE FROM memories WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn route(&self, kind: &str) -> Result<Option<Route>> {
        let database = self.database.lock().unwrap();
        let found = database.query_row(
            "SELECT provider, model, effort FROM routes WHERE kind = ?1",
            [kind],
            |row| Ok(Route { provider: row.get(0)?, model: row.get(1)?, effort: row.get(2)? }),
        );
        match found {
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            found => found.map(Some),
        }
    }

    // None puts the kind back to the AI of whichever bot asks.
    pub fn set_route(&self, kind: &str, route: Option<&Route>) -> Result<()> {
        let database = self.database.lock().unwrap();
        match route {
            None => database.execute("DELETE FROM routes WHERE kind = ?1", [kind])?,
            Some(route) => database.execute(
                "INSERT OR REPLACE INTO routes (kind, provider, model, effort) VALUES (?1, ?2, ?3, ?4)",
                params![kind, route.provider, route.model, route.effort],
            )?,
        };
        Ok(())
    }

    pub fn lead(&self) -> Result<i64> {
        let database = self.database.lock().unwrap();
        database.query_row("SELECT id FROM bots WHERE leads", [], |row| row.get(0))
    }

    pub fn set_lead(&self, id: i64) -> Result<()> {
        self.bot(id)?;
        self.database.lock().unwrap().execute("UPDATE bots SET leads = (id = ?1)", [id])?;
        Ok(())
    }

    // Forgets the bot, unless it's the main one. The files it worked on are never touched.
    pub fn forget(&self, id: i64) -> Result<()> {
        let database = self.database.lock().unwrap();
        let forgetting = database.unchecked_transaction()?;
        if forgetting.execute("DELETE FROM bots WHERE id = ?1 AND NOT leads", [id])? == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        // Its assignments hold its briefs and results, so they go with it.
        forgetting.execute("DELETE FROM assignments WHERE from_bot = ?1 OR to_bot = ?1", [id])?;
        forgetting.commit()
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

impl Record {
    pub fn create_assignment(&self, new: &NewAssignment) -> Result<Assignment> {
        self.create_named_assignment(new, "")
    }

    pub(crate) fn create_named_assignment(
        &self,
        new: &NewAssignment,
        name: &str,
    ) -> Result<Assignment> {
        let database = self.database.lock().unwrap();
        database.query_row(
            "INSERT INTO assignments (parent, from_bot, to_bot, brief, state, provider, model, effort,
                 created, updated, helper)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10) RETURNING *",
            params![
                new.parent,
                new.from_bot,
                new.to_bot,
                new.brief,
                json(&AssignmentState::Proposed),
                new.provider,
                new.model,
                new.effort,
                now(),
                name,
            ],
            read_assignment,
        )
    }

    pub fn assignment(&self, id: i64) -> Result<Option<Assignment>> {
        let database = self.database.lock().unwrap();
        database
            .query_row("SELECT * FROM assignments WHERE id = ?1", [id], read_assignment)
            .optional()
    }

    pub fn active_assignments(&self) -> Result<Vec<Assignment>> {
        use AssignmentState::{Cancelled, Done, Failed};

        let database = self.database.lock().unwrap();
        let mut query = database.prepare(
            "SELECT * FROM assignments WHERE state NOT IN (?1, ?2, ?3) ORDER BY created, id",
        )?;
        let rows =
            query.query_map([json(&Done), json(&Failed), json(&Cancelled)], read_assignment)?;
        rows.collect()
    }

    pub(crate) fn assignments_for(&self, bot: i64) -> Result<Vec<(Assignment, String)>> {
        use AssignmentState::{Cancelled, Done, Failed};

        let database = self.database.lock().unwrap();
        let mut query = database.prepare(
            "SELECT a.*, COALESCE(b.name, NULLIF(a.helper, ''), 'Local helper') AS name
             FROM assignments a LEFT JOIN bots b ON b.id = a.to_bot
             WHERE from_bot = ?1 AND (state NOT IN (?2, ?3, ?4) OR a.id IN (
                 SELECT id FROM assignments WHERE from_bot = ?1 AND state IN (?2, ?3, ?4)
                 ORDER BY updated DESC, id DESC LIMIT 12
             )) ORDER BY a.updated DESC, a.id DESC",
        )?;
        let rows = query
            .query_map(params![bot, json(&Done), json(&Failed), json(&Cancelled)], |row| {
                Ok((read_assignment(row)?, row.get("name")?))
            })?;
        rows.collect()
    }

    pub fn transition_assignment(
        &self,
        id: i64,
        from: AssignmentState,
        to: AssignmentState,
        note: Option<&str>,
    ) -> Result<bool> {
        if !from.can_become(to) {
            return Err(rusqlite::Error::ToSqlConversionFailure(
                format!("Cannot transition an assignment from {from:?} to {to:?}").into(),
            ));
        }
        let (result, failure) = match to {
            AssignmentState::Done => (note, None),
            AssignmentState::Failed => (None, note),
            _ => (None, None),
        };
        let changed = self.database.lock().unwrap().execute(
            "UPDATE assignments SET state = ?3, updated = ?4, result = ?5, failure = ?6
             WHERE id = ?1 AND state = ?2",
            params![id, json(&from), json(&to), now(), result, failure],
        )?;
        Ok(changed == 1)
    }

    pub fn recover_assignments(&self) -> Result<usize> {
        use AssignmentState::{Failed, Running, WaitingForApproval};

        self.database.lock().unwrap().execute(
            "UPDATE assignments SET state = ?1, updated = ?2, failure = 'Numo closed while this was running'
             WHERE state IN (?3, ?4)",
            params![json(&Failed), now(), json(&Running), json(&WaitingForApproval)],
        )
    }
}

fn read_assignment(row: &rusqlite::Row<'_>) -> Result<Assignment> {
    Ok(Assignment {
        id: row.get("id")?,
        parent: row.get("parent")?,
        from_bot: row.get("from_bot")?,
        to_bot: row.get("to_bot")?,
        brief: row.get("brief")?,
        state: from_json(&row.get::<_, String>("state")?)?,
        provider: row.get("provider")?,
        model: row.get("model")?,
        effort: row.get("effort")?,
        created: row.get("created")?,
        updated: row.get("updated")?,
        result: row.get("result")?,
        failure: row.get("failure")?,
    })
}

// The batch a bot is in the middle of making, until it's safely in the chat.
impl Record {
    pub(crate) fn save_journal(&self, bot: i64, line: usize, batch: &Batch) -> io::Result<()> {
        let saved = self.database.lock().unwrap().execute(
            "INSERT OR REPLACE INTO journal (bot, line, body) VALUES (?1, ?2, ?3)",
            params![bot, line as i64, json(batch)],
        );
        saved.map(|_| ()).map_err(io::Error::other)
    }

    pub(crate) fn journal(&self, bot: i64) -> Result<Option<(usize, Batch)>> {
        let database = self.database.lock().unwrap();
        let found =
            database.query_row("SELECT line, body FROM journal WHERE bot = ?1", [bot], |row| {
                Ok((row.get::<_, i64>(0)? as usize, from_json(&row.get::<_, String>(1)?)?))
            });
        match found {
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            found => found.map(Some),
        }
    }

    pub(crate) fn has_line(&self, bot: i64, position: usize) -> bool {
        let database = self.database.lock().unwrap();
        let found = database.query_row(
            "SELECT 1 FROM lines WHERE bot = ?1 AND position = ?2",
            params![bot, position as i64],
            |_| Ok(()),
        );
        found.is_ok()
    }

    pub(crate) fn end_journal(&self, bot: i64) -> Result<()> {
        self.database.lock().unwrap().execute("DELETE FROM journal WHERE bot = ?1", [bot])?;
        Ok(())
    }
}

pub(crate) struct Backups<'a> {
    pub record: &'a Record,
    pub bot: i64,
    pub line: usize,
}

impl Backups<'_> {
    pub fn keep(&self, number: usize, body: &[u8]) -> io::Result<()> {
        let saved = self.record.database.lock().unwrap().execute(
            "INSERT OR REPLACE INTO backups (bot, line, number, body) VALUES (?1, ?2, ?3, ?4)",
            params![self.bot, self.line as i64, number as i64, body],
        );
        saved.map(|_| ()).map_err(io::Error::other)
    }

    pub fn get(&self, number: usize) -> io::Result<Vec<u8>> {
        let found = self.record.database.lock().unwrap().query_row(
            "SELECT body FROM backups WHERE bot = ?1 AND line = ?2 AND number = ?3",
            params![self.bot, self.line as i64, number as i64],
            |row| row.get(0),
        );
        found.map_err(io::Error::other)
    }
}

pub fn is_plain(path: &Path) -> io::Result<bool> {
    let mut start = Vec::new();
    match File::open(path) {
        Ok(file) => _ = file.take(PLAIN.len() as u64).read_to_end(&mut start)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(start == PLAIN)
}

// Early versions of Numo kept everything in the open.
fn encrypt(path: &Path, key: &str) -> Result<()> {
    let safe = path.with_extension("encrypting");
    _ = fs::remove_file(&safe);
    let old = Connection::open(path)?;
    let version: i64 = old.pragma_query_value(None, "user_version", |row| row.get(0))?;
    old.execute("ATTACH ?1 AS safe KEY ?2", params![safe.to_string_lossy(), format!("x'{key}'")])?;
    old.query_row("SELECT sqlcipher_export('safe')", [], |_| Ok(()))?;
    old.execute_batch(&format!("PRAGMA safe.user_version = {version}; DETACH safe;"))?;
    old.close().map_err(|(_, error)| error)?;
    // Only replaces the old one once the new one opens.
    drop(Record::unlock(&safe, key)?);
    fs::rename(&safe, path)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
    for end in ["-wal", "-shm"] {
        _ = fs::remove_file(format!("{}{end}", path.display()));
        _ = fs::remove_file(format!("{}{end}", safe.display()));
    }
    Ok(())
}

pub fn new_key() -> io::Result<String> {
    let mut random = [0; 32];
    #[cfg(unix)]
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    #[cfg(windows)]
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    Ok(random.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("records always serialize")
}

fn from_json<T: DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error.into())
    })
}

fn place(about: &About) -> (Option<i64>, Option<String>) {
    match about {
        About::Everyone => (None, None),
        About::Bot(bot) => (Some(*bot), None),
        About::Folder(folder) => (None, Some(folder.display().to_string())),
    }
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::tests::scratch;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn a_bot_survives_a_restart() {
        let base = scratch("record");
        let path = base.join("numo.db");
        let (id, saved) = {
            let record = Record::open(&path, KEY).unwrap();
            let look = Look { shape: 3, color: 4 };
            let mut bot = record
                .create(&Bot {
                    name: "Receipts".into(),
                    role: "Sorts receipts".into(),
                    soul: "Fussy about totals".into(),
                    look,
                    model: "haiku".into(),
                    effort: "low".into(),
                    ..Bot::default()
                })
                .unwrap();
            assert!(bot.ask_first && bot.folder.is_none() && bot.look == look);
            assert_eq!(bot.soul, "Fussy about totals");
            assert_eq!((bot.model.as_str(), bot.effort.as_str()), ("haiku", "low"));
            bot.folder = Some("/Receipts".into());
            bot.skills = vec!["ponytail".into()];
            bot.plan.steps.push(Step { title: "Read them".into(), status: Status::Doing });
            bot.plan.facts.push("Totals are in USD".into());
            record.save(&mut bot).unwrap();
            record.save_line(bot.id, 0, &Line::Ask("Sort these".into())).unwrap();
            record.save_line(bot.id, 1, &Line::Reply("Wor".into())).unwrap();
            record.save_line(bot.id, 1, &Line::Reply("Working".into())).unwrap();
            (bot.id, bot)
        };
        let on_disk = std::fs::read(&path).unwrap();
        let words = b"Sort these";
        assert!(!on_disk.windows(words.len()).any(|part| part == words), "encrypted on disk");
        assert!(Record::open(&path, &KEY.replace('0', "1")).is_err(), "the wrong key is refused");
        let record = Record::open(&path, KEY).unwrap();
        assert_eq!(record.bot(id).unwrap(), saved);
        let lines = vec![Line::Ask("Sort these".into()), Line::Reply("Working".into())];
        assert_eq!(record.lines(id).unwrap(), lines);
        assert_eq!((record.lead().unwrap(), record.bots().unwrap()[0].id), (0, 0));
        record.set_lead(id).unwrap();
        assert_eq!((record.lead().unwrap(), record.bots().unwrap()[0].id), (id, id));
        assert!(record.forget(id).is_err(), "there's always a main bot");
        assert!(record.set_lead(99).is_err());
        record.set_lead(0).unwrap();
        record.forget(id).unwrap();
        assert_eq!(record.bots().unwrap().len(), 1);
        assert!(record.lines(id).unwrap().is_empty());
        // Windows can't remove a file that's still open.
        drop(record);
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
        for time in 0..2 {
            assert_eq!(is_plain(&path).unwrap(), time == 0);
            let record = Record::open(&path, KEY).unwrap();
            let bots = record.bots().unwrap();
            assert_eq!(bots.len(), 2);
            assert_eq!((bots[0].name.as_str(), bots[1].name.as_str()), ("Numo", "Bot 1"));
            assert!(!bots[0].soul.is_empty() && bots[1].soul.is_empty());
            assert_eq!(bots[1].folder.as_deref(), Some(Path::new("/Receipts")));
            assert_eq!(record.lines(1).unwrap(), vec![Line::Ask("Sort these".into())]);
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
