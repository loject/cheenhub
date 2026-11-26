use super::is_iso_4217;

#[test]
fn rejects_unknown_and_noncanonical_currency_codes() {
    for code in ["RUB", "USD", "EUR", "JPY"] {
        assert!(is_iso_4217(code), "{code}");
    }
    for code in ["ABC", "ZZZ", "rub", "RU", "RUB "] {
        assert!(!is_iso_4217(code), "{code}");
    }
}
