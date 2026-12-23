// Runs one job without a window, saying yes to every change:
// cargo run -p numo-core --example run -- <folder> "<request>"
use std::{
    env, fs, io,
    path::Path,
    sync::{Arc, mpsc},
    time::Instant,
};

use numo_core::{Answer, Job, Line, Places, Record, Update, claude_code, new_key, relay};

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["relay", door] => relay(Path::new(door)),
        [folder, request] => run(Path::new(folder), request),
        _ => Err(io::Error::other("usage: run <folder> <request>")),
    }
}

fn run(folder: &Path, request: &str) -> io::Result<()> {
    let home = env::temp_dir().join(format!("numo-run-{}", std::process::id()));
    fs::create_dir_all(&home)?;
    let record = Arc::new(Record::open(&home.join("numo.db"), &new_key()?)?);
    let places = Places {
        home: home.clone(),
        numo: env::current_exe()?,
        claude: claude_code::find()?,
        codex: numo_core::codex::find(),
        api_key: None,
    };
    let (sender, updates) = mpsc::channel();
    let job = Job::open(record, 0, places, move |update| _ = sender.send(update))?;
    job.use_folder(folder)?;
    job.set_ask_first(false);

    let started = Instant::now();
    job.send(request)?;
    for update in updates {
        match update {
            Update::Added(Line::Card { card, .. }) => {
                println!("[asked] {card:?}");
                job.answer(job.lines().len() - 1, Answer::Text("Use your best judgement.".into()));
            }
            Update::Problem(problem) => println!("[problem] {problem}"),
            Update::Ended(ended) => {
                println!("[ended] {ended:?}");
                break;
            }
            _ => {}
        }
    }
    for line in job.lines() {
        match line {
            Line::Ask(text) => println!("> {text}"),
            Line::Reply(text) => println!("\n{text}\n"),
            Line::Note(text) => println!("[{text}]"),
            Line::Helpers(helpers) => println!("{helpers:#?}"),
            Line::Changed(batch) => println!("[changed] {}: {:?}", batch.summary, batch.changes),
            Line::Remembered { text, .. } => println!("[remembered] {text}"),
            Line::Card { .. } => {}
        }
    }
    println!("{:#?}\n{:.0} seconds", job.bot().plan, started.elapsed().as_secs_f32());
    drop(job);
    fs::remove_dir_all(home)
}
