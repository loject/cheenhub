use super::*;

#[test]
fn color_hex_round_trips_full_rgb_range() {
    let color = FolderColor {
        red: 0,
        green: 127,
        blue: 255,
    };

    assert_eq!(parse_color(&color_hex(color)), Some(color));
    assert_eq!(color_hex(color), "#007fff");
}

#[test]
fn invalid_color_is_rejected_without_panicking() {
    for value in ["", "#fff", "#12gh56", "#é1234", "#12345678", "123456"] {
        assert_eq!(parse_color(value), None);
    }
}
