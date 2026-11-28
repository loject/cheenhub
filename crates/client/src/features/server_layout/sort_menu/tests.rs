use super::*;

#[test]
fn arrow_navigation_wraps_and_handles_initial_focus() {
    let down = Key::Named(NamedKey::ArrowDown);
    let up = Key::Named(NamedKey::ArrowUp);

    assert_eq!(navigation_index(&down, None, 3), Some(0));
    assert_eq!(navigation_index(&up, None, 3), Some(2));
    assert_eq!(navigation_index(&down, Some(2), 3), Some(0));
    assert_eq!(navigation_index(&up, Some(0), 3), Some(2));
    assert_eq!(navigation_index(&down, Some(0), 0), None);
}

#[test]
fn home_and_end_select_menu_edges() {
    assert_eq!(
        navigation_index(&Key::Named(NamedKey::Home), Some(1), 3),
        Some(0)
    );
    assert_eq!(
        navigation_index(&Key::Named(NamedKey::End), Some(1), 3),
        Some(2)
    );
    assert_eq!(
        navigation_index(&Key::Named(NamedKey::Escape), Some(1), 3),
        None
    );
}
