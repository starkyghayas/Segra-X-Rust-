use number_utils_rs::port::clamp_int;

#[test]
fn javascript_rounding() {
    assert_eq!(clamp_int("2.5".into(), -10.0, 10.0, 4.0), Ok(3.0));
    assert_eq!(clamp_int("-2.5".into(), -10.0, 10.0, 4.0), Ok(-2.0));
    assert!(
        clamp_int("-0.5".into(), -1.0, 1.0, 4.0)
            .unwrap()
            .is_sign_negative()
    );
    assert_eq!(clamp_int("-1.6".into(), -10.0, 10.0, 4.0), Ok(-2.0));
}

#[test]
fn javascript_number_parsing() {
    assert_eq!(
        clamp_int(" 1.25e2\u{feff}".into(), 0.0, 200.0, 4.0),
        Ok(125.0)
    );
    assert_eq!(clamp_int("0x10".into(), 0.0, 20.0, 4.0), Ok(16.0));
    assert_eq!(clamp_int("0b101".into(), 0.0, 20.0, 4.0), Ok(5.0));
    assert_eq!(clamp_int("0o10".into(), 0.0, 20.0, 4.0), Ok(8.0));
    assert_eq!(clamp_int(" ".into(), 0.0, 10.0, 4.0), Ok(4.0));
    assert_eq!(clamp_int("inf".into(), 0.0, 10.0, 4.0), Ok(4.0));
    assert_eq!(clamp_int("12px".into(), 0.0, 10.0, 4.0), Ok(4.0));
    assert_eq!(clamp_int("-0x10".into(), 0.0, 10.0, 4.0), Ok(4.0));
}

#[test]
fn clamping_and_fallback() {
    assert_eq!(clamp_int("2.5".into(), 0.0, 10.0, 4.0), Ok(3.0));
    assert_eq!(clamp_int("-2.5".into(), -10.0, 10.0, 4.0), Ok(-2.0));
    assert_eq!(clamp_int("bad".into(), 0.0, 10.0, 15.0), Ok(10.0));
    assert_eq!(clamp_int("bad".into(), 10.0, 3.0, 4.0), Ok(3.0));
}

#[test]
fn nan_and_signed_zero() {
    assert!(clamp_int("0".into(), f64::NAN, 10.0, 4.0).unwrap().is_nan());
    assert!(clamp_int("0".into(), 0.0, f64::NAN, 4.0).unwrap().is_nan());
    assert!(
        clamp_int("-0".into(), -1.0, 1.0, 4.0)
            .unwrap()
            .is_sign_negative()
    );
    assert!(
        clamp_int("-0".into(), 0.0, 1.0, 4.0)
            .unwrap()
            .is_sign_positive()
    );
    assert!(
        clamp_int("-0".into(), -1.0, 0.0, 4.0)
            .unwrap()
            .is_sign_negative()
    );
    assert!(
        clamp_int("0".into(), 0.0, 0.0, 4.0)
            .unwrap()
            .is_sign_positive()
    );
    assert!(
        clamp_int("NaN".into(), 0.0, 1.0, f64::NAN)
            .unwrap()
            .is_nan()
    );
    assert!(
        clamp_int("Infinity".into(), 0.0, 1.0, f64::INFINITY)
            .unwrap()
            .is_finite()
    );
}
