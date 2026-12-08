use slint::{Model, VecModel};
use zbus::zvariant::{OwnedObjectPath, Value};

use super::*;
use crate::account_list::AccountList;
use crate::daemon_connection::DaemonEvent;
use crate::properties::testing::of;
use crate::settings_view::DesktopSettings;

#[test]
fn rows_are_changed_one_by_one() {
    let model = VecModel::from(vec![1, 2, 3]);
    sync_rows(&model, vec![1, 5]);
    assert_eq!(model.iter().collect::<Vec<_>>(), vec![1, 5]);
    sync_rows(&model, vec![1, 5, 7, 8]);
    assert_eq!(model.iter().collect::<Vec<_>>(), vec![1, 5, 7, 8]);
    sync_rows(&model, vec![]);
    assert_eq!(model.row_count(), 0);
}

#[test]
fn the_view_of_two_accounts_names_the_one_shown() {
    let mut list = AccountList::new(String::new(), "0.2.5", "c");
    let paths: Vec<OwnedObjectPath> = ["/org/konedrive/Accounts/aaaaaaaaaaaa", "/org/konedrive/Accounts/bbbbbbbbbbbb"]
        .iter()
        .map(|path| OwnedObjectPath::try_from(*path).unwrap())
        .collect();
    list.apply_daemon(DaemonEvent::Fetched(Ok(of([("List", Value::from(paths))]))));
    let app = App::new(list, DesktopSettings::default(), "/home/u".into());
    let view = View::of(&app, 0);
    assert_eq!(view.window.page, "status");
    assert_eq!(view.window.title, "Status · aaaaaaaaaaaa");
    assert_eq!(view.window.current, 0);
    assert_eq!(view.window.switcher_label, "aaaaaaaaaaaa");
    assert_eq!(view.accounts.len(), 2);
    assert_eq!(view.window.version_line, "Version 0.2.5");
    assert!(view.window.show_status && !view.window.show_add_entry);
}
