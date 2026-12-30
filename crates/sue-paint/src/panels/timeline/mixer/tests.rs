use super::*;

#[test]
fn the_scale_of_a_fader_and_a_meter_is_the_same() {
    assert_eq!(height_of(SILENT), 0.0);
    assert_eq!(height_of(LOUDEST), 1.0);
    assert_eq!(height_of(decibels(1.0)), height_of(0.0));
    assert_eq!(height_of(decibels(0.0)), 0.0);
    assert!((decibels(0.5) + 6.0206).abs() < 1e-4);
}
