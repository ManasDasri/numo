use crate::{Helper, HelperState, Plan, Status};

// A short question about how the job is going, answered from the job itself instead of the AI.
pub fn asks_progress(heard: &str) -> bool {
    const ASKS: &[&str] = &[
        "what are you doing",
        "what are you up to",
        "what's happening",
        "what is happening",
        "how's it going",
        "how is it going",
        "how are you getting on",
        "where are you at",
        "where are we",
        "what's the status",
        "what is the status",
        "status update",
        "any progress",
        "how far along",
        "are you done",
        "are you finished",
        "is it done",
    ];
    let all: Vec<_> = crate::turn::words(&heard.replace('’', "'")).collect();
    let said = format!(" {} ", all.join(" "));
    // The question alone, give or take a word or two. Anything more may be a request for the bot.
    let alone = |ask: &str| all.len() <= ask.split(' ').count() + 2;
    ASKS.iter().any(|ask| alone(ask) && said.contains(&format!(" {ask} ")))
}

// What's really going on, in a sentence or two to be spoken: the step, the helpers, and whether
// the job waits on the user. Nothing here comes from the AI's own words except step titles.
pub fn report(plan: &Plan, helpers: &[Helper], waiting_on_you: bool) -> String {
    let mut said = Vec::new();
    if waiting_on_you {
        said.push("I'm waiting on you. There's a question on the screen.".to_owned());
    }
    let steps: Vec<_> = plan.steps.iter().filter(|step| step.status != Status::Dropped).collect();
    match steps.iter().position(|step| step.status == Status::Doing) {
        Some(at) => said.push(format!(
            "I'm on step {} of {}: {}.",
            at + 1,
            steps.len(),
            steps[at].title.trim_end_matches('.')
        )),
        None if !steps.is_empty() && steps.iter().all(|step| step.status == Status::Done) => {
            said.push("All the steps are done. I'm writing up the answer.".to_owned())
        }
        None if !waiting_on_you => said.push("I'm still working on it.".to_owned()),
        None => {}
    }
    let names = |want: fn(&HelperState) -> bool| -> Vec<&str> {
        helpers
            .iter()
            .filter(|helper| want(&helper.state))
            .map(|helper| helper.name.as_str())
            .collect()
    };
    let working = names(|state| matches!(state, HelperState::Working | HelperState::Waiting));
    let done = names(|state| matches!(state, HelperState::Done { .. }));
    let failed = names(|state| matches!(state, HelperState::Failed(_)));
    if !working.is_empty() {
        let verb = if working.len() == 1 { "is" } else { "are" };
        said.push(format!("{} {verb} still on it.", list(&working)));
    }
    if !done.is_empty() {
        said.push(format!("{} finished.", list(&done)));
    }
    if !failed.is_empty() {
        said.push(format!("{} ran into a problem.", list(&failed)));
    }
    said.join(" ")
}

fn list(names: &[&str]) -> String {
    match names {
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        [] => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{asks_progress, report};
    use crate::{Helper, HelperState, Plan, Status, Step};

    fn helper(name: &str, state: HelperState) -> Helper {
        Helper {
            name: name.into(),
            assignment_id: None,
            bot_id: None,
            task: String::new(),
            look: None,
            state,
            ran_on: String::new(),
        }
    }

    #[test]
    fn status_questions_are_caught_and_requests_are_not() {
        for asked in [
            "What are you doing?",
            "hey, how's it going",
            "Are you done yet?",
            "Status update.",
            "How’s it going?",
        ] {
            assert!(asks_progress(asked), "{asked}");
        }
        for request in [
            "What are you doing with the March receipts, just total them",
            "Do the April ones too",
            "how is it going to handle duplicates in the folder then",
            "Are you done? Then do April too.",
            "Where are we? Add the May receipts too.",
        ] {
            assert!(!asks_progress(request), "{request}");
        }
    }

    #[test]
    fn the_report_says_only_what_the_job_shows() {
        let step = |title: &str, status| Step { title: title.into(), status };
        let plan = Plan {
            goal: String::new(),
            steps: vec![
                step("Read the invoices", Status::Done),
                step("Match them to the bank", Status::Doing),
                step("Old idea", Status::Dropped),
                step("Write the table", Status::Todo),
            ],
            facts: vec![],
        };
        let helpers = [
            helper("Receipts", HelperState::Done { quotes: 3 }),
            helper("Bank", HelperState::Working),
            helper("Tax", HelperState::Working),
            helper("Mail", HelperState::Failed("no access".into())),
        ];
        assert_eq!(
            report(&plan, &helpers, false),
            "I'm on step 2 of 3: Match them to the bank. Bank and Tax are still on it. Receipts finished. Mail ran into a problem."
        );
        assert_eq!(
            report(&Plan::default(), &[], true),
            "I'm waiting on you. There's a question on the screen."
        );
        assert_eq!(report(&Plan::default(), &[], false), "I'm still working on it.");
    }
}
