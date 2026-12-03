use hap_model::{
    ColumnId, CoreError, FloorId, MaterialRefId, Mm, ModuleGrid, OpeningId, PluginId, Point2,
    Point3, ProjectId, RoomId, SQM_PER_TSUBO, StairId, WallId,
};

#[test]
fn t_m01_mm_arithmetic_and_id_roundtrip() {
    assert_eq!(Mm(910) + Mm(910), Mm(1820));
    assert_eq!(Mm(1820) - Mm(910), Mm(910));
    assert_eq!(-Mm(100), Mm(-100));
    assert!((Mm(1820).to_meters() - 1.82).abs() < 1e-12);
    assert!((Mm::area_mm2_to_m2(100_000_000) - 100.0).abs() < 1e-12);
    assert!((Mm::area_m2_to_tsubo(SQM_PER_TSUBO) - 1.0).abs() < 1e-12);

    let pid = ProjectId::new_v4();
    let json = serde_json::to_string(&pid).expect("serialize ProjectId");
    let decoded: ProjectId = serde_json::from_str(&json).expect("deserialize ProjectId");
    assert_eq!(pid, decoded);

    // 全8種の UUID ID と PluginId が往復一致すること
    macro_rules! check_id {
        ($ty:ty) => {{
            let id = <$ty>::new_v7();
            let s = serde_json::to_string(&id).expect("serialize id");
            let back: $ty = serde_json::from_str(&s).expect("deserialize id");
            assert_eq!(id, back);
        }};
    }
    check_id!(FloorId);
    check_id!(RoomId);
    check_id!(WallId);
    check_id!(ColumnId);
    check_id!(OpeningId);
    check_id!(StairId);
    check_id!(MaterialRefId);

    let plugin_id = PluginId::new("sample-plugin_01").expect("valid plugin id");
    let p_json = serde_json::to_string(&plugin_id).expect("serialize PluginId");
    let p_back: PluginId = serde_json::from_str(&p_json).expect("deserialize PluginId");
    assert_eq!(plugin_id, p_back);
}

#[test]
fn t_m02_deny_unknown_fields_on_point2_and_grid() {
    let bad_point2 = r#"{"x":0,"y":0,"z":0}"#;
    let err = serde_json::from_str::<Point2>(bad_point2).expect_err("unknown field must fail");
    assert!(err.to_string().contains("unknown field"));

    let bad_point3 = r#"{"x":0,"y":0,"z":0,"w":1}"#;
    assert!(serde_json::from_str::<Point3>(bad_point3).is_err());

    let bad_grid = r#"{"kind":"shaku910","extra":1}"#;
    assert!(serde_json::from_str::<ModuleGrid>(bad_grid).is_err());

    let bad_custom_grid = r#"{"kind":"custom","pitch":455,"extra":1}"#;
    assert!(serde_json::from_str::<ModuleGrid>(bad_custom_grid).is_err());
}

#[test]
fn boundary_mm_overflow_and_i128_promotion() {
    assert_eq!(Mm(0).checked_add(Mm(0)), Some(Mm(0)));
    assert_eq!(Mm(i64::MAX).checked_add(Mm(1)), None);
    assert_eq!(Mm(i64::MIN).checked_sub(Mm(1)), None);
    assert_eq!(Mm(i64::MAX).checked_mul(2), None);

    // 100m 規模の積を i128 で安全に計算できること
    let large = Mm(100_000);
    let area = large.as_i128() * large.as_i128();
    assert_eq!(area, 10_000_000_000_i128);
    assert_eq!((ModuleGrid::Shaku910 {}).pitch_mm(), Mm(910));
    assert_eq!((ModuleGrid::Meter1000 {}).pitch_mm(), Mm(1000));
    assert_eq!(ModuleGrid::Custom { pitch: Mm(455) }.pitch_mm(), Mm(455));
}

#[test]
fn invalid_uuid_and_plugin_id_are_rejected() {
    assert!(serde_json::from_str::<WallId>(r#""not-a-uuid""#).is_err());
    assert!(serde_json::from_str::<PluginId>(r#""""#).is_err());
    assert!(serde_json::from_str::<PluginId>(r#""UpperCase""#).is_err());
    assert!(serde_json::from_str::<PluginId>(r#""bad/path""#).is_err());

    let err = PluginId::new("Bad.Plugin").expect_err("invalid plugin id");
    assert_eq!(err, CoreError::InvalidPluginId("Bad.Plugin".to_string()));
    assert_eq!(err.error_code(), "HAP-MODEL-001");
}
