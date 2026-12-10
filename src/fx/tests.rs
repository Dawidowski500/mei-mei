use super::*;

#[test]
fn converts_ecb_quote_in_the_correct_direction_and_rounds() {
    let xml = r#"<Cube><Cube time='2026-12-09'><Cube currency='USD' rate='1.125'/><Cube currency='GBP' rate='0.8'/></Cube></Cube>"#;
    let rate = parse(xml).unwrap();
    assert_eq!(rate.to_eur(10000), Some(12500));
    assert_eq!(rate.to_eur(9999), Some(12499));
    assert_eq!(rate.to_eur(2), Some(3));
    assert!(parse(&xml.replace("0.8", "0.00000")).is_err());
}
