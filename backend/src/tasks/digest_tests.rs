//! A board's changes told in the push's words (`push_text::Texts`, which
//! implements `rave_tasks::digest::Words`).

use crate::push_text::Texts;
use crate::tasks::digest::{summary, Change, Did, Item};

const ALEX: &str = "@alex:example.com";
const BOB: &str = "@bob:example.com";
const EN: Texts = Texts::EN;

fn item(by: &str, change: Change, card: &str, label: &str) -> Item {
    Item { by: by.into(), name: by[1..by.find(':').unwrap()].into(), agent: false, change, card: card.into(), label: label.into(), task: Some(format!("t-{card}")) }
}

#[test]
fn a_bundle_sums_up_per_person_and_kind() {
    let items = vec![
        item(ALEX, Change::Moved, "c1", "#1"),
        item(BOB, Change::Added, "c9", "#9"),
        item(ALEX, Change::Moved, "c2", "#2"),
        item(ALEX, Change::Commented, "c42", "#42"),
        item(ALEX, Change::Moved, "c1", "#1"),
        item(ALEX, Change::Moved, "c3", "#3"),
        item(ALEX, Change::Commented, "c42", "#42"),
    ];
    let b = summary(&items);
    assert_eq!(b.text(&EN), "alex moved 3 cards, commented on #42; bob added #9");
    assert_eq!(b.task, None, "several cards: the board");
    assert_eq!(b.actors[0].changes[0], Did { change: Change::Moved, count: 3, card: None });

    let mut agent = item(BOB, Change::Commented, "c9", "");
    agent.agent = true;
    let one = summary(&[item(BOB, Change::Changed, "c9", "#9"), agent]);
    assert_eq!(one.text(&EN), "bob changed #9; bob (agent) commented on a card");
    assert_eq!(one.task.as_deref(), Some("t-c9"), "one card: that card");

    // In the user's language.
    let sv = Texts::new("sv");
    assert_eq!(b.text(&sv), "alex flyttade 3 kort, kommenterade #42; bob lade till #9");
    assert_eq!(one.text(&sv), "bob ändrade #9; bob (agent) kommenterade ett kort");
}

