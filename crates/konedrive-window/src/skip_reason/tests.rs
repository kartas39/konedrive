use super::*;
use konedrive_dbus::rows::NotInFolder;

#[test]
fn each_reason_has_its_sentence_and_an_unknown_one_the_general_one() {
    assert!(text("onenote").starts_with("A OneNote notebook"));
    assert_eq!(text("something-new"), "It is neither a file nor a folder konedrive can show.");
}

#[test]
fn an_item_not_here_says_only_why() {
    let item = NotInFolder { path: "/d/x".into(), reason: "shared".into(), waits: String::new(), here: String::new() };
    assert_eq!(why(&item), text("shared"));
}

#[test]
fn an_item_still_here_says_where_it_is() {
    let item = NotInFolder {
        path: "/d/x".into(),
        reason: "name-too-long".into(),
        waits: "uploads:2".into(),
        here: "/home/u/OneDrive/x".into(),
    };
    let why = why(&item);
    assert!(why.starts_with(text("name-too-long")));
    assert!(why.ends_with(" It is at /home/u/OneDrive/x."));
}
