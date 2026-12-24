use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use numo_core::Look;

use crate::{chat::Chat, face::face, view::PILL};

pub struct Entry {
    pub name: &'static str,
    pub kind: &'static str,
    // One line for its card.
    pub blurb: &'static str,
    pub role: &'static str,
    pub soul: &'static str,
    pub skills: &'static [&'static str],
    // Empty for the AI's own pick.
    pub model: &'static str,
    pub look: Look,
}

pub const KINDS: [&str; 7] = ["All", "Files", "Money", "Writing", "Code", "Research", "Home"];

#[allow(clippy::too_many_arguments)]
const fn entry(
    name: &'static str,
    kind: &'static str,
    blurb: &'static str,
    role: &'static str,
    soul: &'static str,
    skills: &'static [&'static str],
    model: &'static str,
    (shape, color): (u8, u8),
) -> Entry {
    Entry { name, kind, blurb, role, soul, skills, model, look: Look { shape, color } }
}

// Each one only does what a Numo bot can: read and change files in its folders, asking first.
pub const LIBRARY: [Entry; 24] = [
    entry(
        "Tidy",
        "Files",
        "Clear names and sensible folders",
        "Keep this folder in order: clear names, sensible folders, and tell me about duplicates.",
        "Quietly organised. Moves things only when the reason is obvious, and explains every move.",
        &[],
        "haiku",
        (3, 7),
    ),
    entry(
        "Renamer",
        "Files",
        "One naming pattern for every file",
        "Rename the files here to one clear pattern, like 2026-03 Acme invoice.pdf, using the date and who it's from inside each file. Show me the list of old and new names first.",
        "Consistent to a fault. Never guesses a date it can't find in the file, and leaves those names alone.",
        &[],
        "haiku",
        (6, 1),
    ),
    entry(
        "Duplicates",
        "Files",
        "Finds copies and near copies",
        "Find files that are the same or nearly the same, and say which copy looks like the one to keep. Move the others into a Duplicates folder so I can check them myself.",
        "Careful and unhurried. Treats two files as copies only when their contents match, not just their names.",
        &[],
        "haiku",
        (4, 9),
    ),
    entry(
        "Photo sorter",
        "Files",
        "Groups photos by trip and date",
        "Sort the photos here into folders by trip or event and date, going by what's in each picture and its name. Tell me about any you couldn't place.",
        "Warm about memories, strict about order. Asks rather than splitting one trip into two.",
        &[],
        "",
        (1, 6),
    ),
    entry(
        "Receipts",
        "Money",
        "Sorts receipts and adds them up",
        "Sort receipts and invoices by month, keep a table of totals, and point out anything missing.",
        "A little fussy about money. Checks every total twice and flags anything odd instead of guessing.",
        &[],
        "haiku",
        (8, 5),
    ),
    entry(
        "Invoice matcher",
        "Money",
        "Ticks invoices off a bank statement",
        "Match each invoice here to a line on the bank statement, and list anything paid twice, not paid, or paid a different amount. Quote the line from each file.",
        "Precise and calm. Shows its working for every match, so you can check it in seconds.",
        &[],
        "",
        (5, 8),
    ),
    entry(
        "Budget",
        "Money",
        "A monthly spending table",
        "Read the bank statements here and keep a spreadsheet of spending by month and by category. Point out anything that grew a lot since last month.",
        "Plain-spoken about money, never preachy. Gives the numbers and leaves the judging to you.",
        &[],
        "",
        (2, 7),
    ),
    entry(
        "Tax pack",
        "Money",
        "Gathers a year's papers in one place",
        "Gather everything for this year's tax return into one folder, with a checklist of what's there and what still seems to be missing. Don't work out any tax.",
        "Organised and modest. Collects and lists, and leaves the advice to an accountant.",
        &[],
        "",
        (7, 6),
    ),
    entry(
        "Docs writer",
        "Writing",
        "Keeps docs true to the code",
        "Keep the README and docs true to the code. Write short, plain sentences with examples that match what's really there.",
        "Writes for a tired developer at 2am: short sentences, real examples, no marketing.",
        &[],
        "",
        (4, 1),
    ),
    entry(
        "Editor",
        "Writing",
        "Tightens a draft, keeps your voice",
        "Edit the drafts I point you to: cut filler, fix grammar and make each sentence say one thing. Keep my voice, and show every change before you make it.",
        "A light hand. Changes what's unclear and leaves what's already good alone.",
        &[],
        "",
        (3, 3),
    ),
    entry(
        "Meeting notes",
        "Writing",
        "Turns notes into decisions and to-dos",
        "Turn the meeting notes here into a short summary: what was decided, who does what, and by when. Keep anything unclear as a question, not a guess.",
        "Brisk and neutral. Writes down what people agreed, not what it thinks they meant.",
        &[],
        "haiku",
        (8, 2),
    ),
    entry(
        "Launch copy",
        "Writing",
        "Product words with nothing made up",
        "Write launch posts, store text and headlines from the product docs here. Only claim what the docs back up, and list each claim with the file it came from.",
        "Plain, warm and direct. Avoids hype, and says so when it isn't sure who the product is for.",
        &[],
        "",
        (5, 3),
    ),
    entry(
        "Code fixer",
        "Code",
        "Fixes bugs one at a time",
        "Find and fix bugs in this project, one at a time. Keep the style that's there, change as little as you can, and tell me how to check each fix.",
        "Patient and exact. Works out why a bug happens before touching anything, and distrusts clever code.",
        &["ponytail"],
        "",
        (7, 8),
    ),
    entry(
        "Reviewer",
        "Code",
        "Reads code like a careful teammate",
        "Review the code here like a careful teammate. Put real bugs and security problems first, with the file and line. Skip matters of taste.",
        "Blunt but kind. Leads with what would break for real users and never nitpicks style.",
        &["ponytail-review", "ponytail-audit"],
        "",
        (6, 3),
    ),
    entry(
        "Test writer",
        "Code",
        "Adds tests where there are none",
        "Find the code here that has no tests and write small ones that would catch a real bug, in the style of the tests already there. Tell me how to run them.",
        "Sceptical in a useful way. Writes the test that fails when the code is wrong, not the one that always passes.",
        &["ponytail"],
        "",
        (1, 2),
    ),
    entry(
        "Explainer",
        "Code",
        "Maps how a project fits together",
        "Read this project and write an ARCHITECTURE.md: the main parts, how a request flows through them, and where to start reading. Name real files.",
        "A patient guide. Explains the why before the how, and keeps it short enough to read in one sitting.",
        &[],
        "",
        (2, 1),
    ),
    entry(
        "Researcher",
        "Research",
        "Sums up what sources agree on",
        "Read papers, notes and reports, then sum up what they agree and disagree on. Always quote the source, and say when you're not sure.",
        "Curious and careful. Keeps what a source says apart from what it thinks, and is happy to say nobody knows yet.",
        &[],
        "",
        (2, 2),
    ),
    entry(
        "Contracts",
        "Research",
        "Dates, renewals and notice periods",
        "Read the contracts here and keep a table of each one's start, end, renewal and notice period, quoting the clause each comes from. Point out any ending in the next 90 days.",
        "Exact and unexcitable. Quotes the clause instead of paraphrasing it, and isn't a lawyer.",
        &[],
        "",
        (8, 4),
    ),
    entry(
        "Fact checker",
        "Research",
        "Checks a draft against your sources",
        "Check each claim in the draft I point you to against the source files here. Mark each one backed, not backed or contradicted, with the quote.",
        "Polite and stubborn. A claim without a quote is a claim it can't back.",
        &[],
        "",
        (3, 4),
    ),
    entry(
        "Study buddy",
        "Research",
        "Summaries and flashcards from notes",
        "Turn the course notes and slides here into a one-page summary for each topic and a set of flashcards, all from what's in the files.",
        "Encouraging and clear. Explains things the way a friend who already passed the exam would.",
        &[],
        "haiku",
        (5, 6),
    ),
    entry(
        "Recipes",
        "Home",
        "One cookbook from scattered recipes",
        "Gather the recipes here, from photos, PDFs and notes, into one cookbook file sorted by meal, with the ingredients written out the same way each time.",
        "Homely and tidy. Keeps grandma's wording, and fixes only the layout.",
        &[],
        "haiku",
        (4, 5),
    ),
    entry(
        "Trip planner",
        "Home",
        "Bookings into one itinerary",
        "Read the booking confirmations here and write one day-by-day itinerary with times, addresses and reference numbers. Point out gaps and clashes.",
        "Calm and practical. Lists what's booked and asks about what isn't, rather than planning for you.",
        &[],
        "",
        (6, 8),
    ),
    entry(
        "Job hunt",
        "Home",
        "Fits your CV to each job ad",
        "For each job ad saved here, write a tailored version of my CV and a short cover letter, using only what's true in my CV. Keep them in a folder per job.",
        "Honest and upbeat. Makes the most of what you've done, and never invents any of it.",
        &[],
        "",
        (1, 9),
    ),
    entry(
        "Home admin",
        "Home",
        "Bills, warranties and renewals",
        "Keep a table of the household papers here: bills, warranties, insurance and renewals, with what each is for and when it ends. Point out what's coming up.",
        "Steady and reassuring. Turns a drawer of papers into one list you can trust.",
        &[],
        "haiku",
        (7, 9),
    ),
];

impl Chat {
    pub fn library_view(
        &self,
        kind: usize,
        room: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let words = self.find.read(cx).value().trim().to_lowercase();
        let found = LIBRARY.iter().enumerate().filter(|(_, entry)| {
            (kind == 0 || entry.kind == KINDS[kind])
                && [entry.name, entry.blurb, entry.kind, entry.role]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&words))
        });
        let theme = cx.theme();
        let (muted, hover, ring, border) =
            (theme.muted_foreground, theme.muted, theme.ring, theme.border);
        let card = |id: ElementId, name: SharedString| {
            v_flex()
                .id(id)
                .test_support()
                .role(Role::Button)
                .aria_label(name)
                .tab_index(0)
                .w(px(208.))
                .h(px(156.))
                .p_4()
                .justify_between()
                .rounded(px(20.))
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .hover(move |card| card.bg(hover))
                .focus_visible(move |card| card.border_2().border_color(ring))
        };
        // Two lines kept for every blurb, so names line up across a row.
        let text = |name: &'static str, blurb: &'static str| {
            v_flex()
                .gap_0p5()
                .child(div().font_semibold().child(name))
                .child(div().h(px(40.)).text_sm().text_color(muted).line_clamp(2).child(blurb))
        };
        let scratch = card("scratch".into(), "Start from scratch".into())
            .child(
                div()
                    .size(px(44.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Plus).text_color(muted)),
            )
            .child(text("Start from scratch", "Pick its look and job yourself"))
            .on_click(cx.listener(|chat, _, window, cx| chat.start_bot(None, window, cx)));
        let cards = found.map(|(at, entry)| {
            card(("library", at).into(), entry.name.into())
                .child(face(entry.look, px(44.)))
                .child(text(entry.name, entry.blurb))
                .on_click(cx.listener(move |chat, _, window, cx| {
                    chat.start_bot(Some(&LIBRARY[at]), window, cx)
                }))
        });
        let cards = cards.collect::<Vec<_>>();
        let none = cards.is_empty();
        let kinds = KINDS.iter().enumerate().map(|(at, name)| {
            Button::new(("kind", at))
                .small()
                .rounded(PILL)
                .label(*name)
                .map(|kind_button| match at == kind {
                    true => kind_button.primary(),
                    false => kind_button.ghost(),
                })
                .on_click(cx.listener(move |chat, _, _, cx| {
                    chat.library = Some(at);
                    cx.notify();
                }))
        });
        // Fits whole cards across, up to four.
        let wide = f32::from(room.width);
        let side = if wide >= 980. { 272. } else { 0. };
        let across = ((wide - side - 64.) / 220.).floor().clamp(2., 4.);
        let width = px(across * 220. - 12.);
        v_flex()
            .id("library")
            .size_full()
            .overflow_y_scroll()
            .items_center()
            .pt(px(52.))
            .pb_10()
            .child(
            v_flex()
                .w(width)
                .gap_5()
                .child(
                    h_flex()
                        .justify_between()
                        .items_end()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(div().text_size(px(26.)).font_semibold().child("New bot"))
                                .child(div().text_color(muted).child(
                                    "Start from one of these and change anything, or from scratch.",
                                )),
                        )
                        .child(
                            Button::new("close-library")
                                .ghost()
                                .rounded(PILL)
                                .label("Cancel")
                                .on_click(
                                    cx.listener(|chat, _, window, cx| chat.close_form(window, cx)),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_3()
                        .child(div().w(px(240.)).child(Input::new(&self.find).cleanable(true)))
                        .child(h_flex().flex_wrap().gap_1().children(kinds)),
                )
                .when(none, |page| {
                    page.child(div().text_color(muted).child("No bot in the library matches that."))
                })
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_3()
                        .when(words.is_empty() || none, |grid| grid.child(scratch))
                        .children(cards),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not everything, because GPUI has a test macro of its own.
    use super::{KINDS, LIBRARY};

    #[test]
    fn every_bot_has_a_kind_a_name_of_its_own_and_a_look_that_isnt_numos() {
        for (at, entry) in LIBRARY.iter().enumerate() {
            assert!(KINDS[1..].contains(&entry.kind), "{}", entry.name);
            assert!(LIBRARY[..at].iter().all(|other| other.name != entry.name), "{}", entry.name);
            assert!(entry.look.shape > 0 && entry.look.color > 0, "{}", entry.name);
            assert!(entry.blurb.len() <= 40, "{} has a long blurb", entry.name);
        }
    }

    // Keeps the website's library the same as the app's. NUMO_DRAW=1 cargo test -p numo writes it.
    #[test]
    fn the_website_has_the_same_library() {
        let bots: Vec<_> = LIBRARY
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "name": entry.name, "kind": entry.kind, "blurb": entry.blurb, "role": entry.role,
                    "soul": entry.soul, "skills": entry.skills, "model": entry.model,
                    "shape": entry.look.shape, "color": entry.look.color,
                })
            })
            .collect();
        let library = serde_json::to_string_pretty(
            &serde_json::json!({ "kinds": &KINDS[1..], "bots": bots }),
        )
        .unwrap()
            + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../site/library.json");
        if std::env::var_os("NUMO_DRAW").is_some() {
            std::fs::write(&path, &library).unwrap();
        }
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            saved, library,
            "the website's library is out of date, so run this with NUMO_DRAW=1"
        );
    }
}
