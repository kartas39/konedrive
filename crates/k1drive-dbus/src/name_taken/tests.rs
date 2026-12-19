use super::*;

#[test]
fn what_holds_a_name_is_read_back_from_what_it_writes() {
    let reason = || "unsupported".to_owned();
    for (taken, code) in [(NameTaken::ByItem { reason: reason() }, "unsupported"), (NameTaken::ByOwnersItem { reason: reason() }, "in-shared-folder: unsupported")] {
        assert_eq!(taken.to_string(), code);
        assert_eq!(NameTaken::parse(code), taken, "{code:?}");
    }
}
