//! TOML round-trips for DDU definitions.

use slipstream_ddu::{
    Alignment, BarLimit, BarTile, BarZone, Binding, Colour, ColourRole, ColourRule, DduCell,
    DduDefinition, DduScope, DeltaBarTile, FormatKind, GearTile, Orientation, ShiftLightStyle,
    ShiftLightsTile, ShiftPoints, TextTile, Tile, TraceTile, ValueFormat, ValueTile,
};

fn round_trip(definition: &DduDefinition) -> Result<DduDefinition, Box<dyn std::error::Error>> {
    let text = toml::to_string(definition)?;
    Ok(toml::from_str(&text)?)
}

#[test]
fn reference_default_round_trips_through_toml() {
    let ddu = DduDefinition::reference_default();
    assert_eq!(round_trip(&ddu).unwrap(), ddu);
}

#[test]
fn reference_default_toml_snapshot() {
    let text = toml::to_string(&DduDefinition::reference_default()).expect("serialise");
    insta::assert_snapshot!("reference_default_ddu", text);
}

#[test]
fn every_tile_kind_round_trips_through_toml() {
    let mut bar = BarTile::new(Binding::raw("Throttle"), 0.0, 1.0);
    bar.label = Some("THR".to_owned());
    bar.max = BarLimit::Binding(Binding::derived("redline_rpm"));
    bar.zones = vec![
        BarZone::new(0.0, 0.8, ColourRole::Positive),
        BarZone::new(0.8, 1.0, Colour::rgb(255, 0, 0)),
    ];
    bar.orientation = Orientation::Vertical;
    let mut leds = ShiftLightsTile::default();
    leds.style = ShiftLightStyle::Leds;
    leds.shift_points = ShiftPoints::Custom {
        first_rpm: 5000.0,
        shift_rpm: 7000.0,
        last_rpm: 7200.0,
        blink_rpm: 7400.0,
    };
    let mut text = TextTile::new("HELLO");
    text.alignment = Alignment::Right;
    let value = ValueTile::new("Best", Binding::raw("LapBestLapTime"))
        .with_format(ValueFormat::new(FormatKind::LapTime, 3))
        .with_rule(
            ColourRule::new("LapBestLapTime < 90")
                .with_text(Colour::Rgba {
                    r: 1,
                    g: 2,
                    b: 3,
                    a: 4,
                })
                .with_border(ColourRole::Accent),
        );
    let ddu = DduDefinition::new("All tiles", 4, 4)
        .with_scope(DduScope::Car("mx5 mx52016".to_owned()))
        .with_cell(DduCell::new("v", 0, 0, Tile::Value(value)).with_update_hz(4))
        .with_cell(DduCell::new("g", 0, 1, Tile::Gear(GearTile::default())))
        .with_cell(DduCell::new("b", 0, 2, Tile::Bar(bar)))
        .with_cell(DduCell::new("s", 0, 3, Tile::ShiftLights(leds)))
        .with_cell(DduCell::new("t", 1, 0, Tile::Trace(TraceTile::default())).with_span(1, 4))
        .with_cell(DduCell::new(
            "d",
            2,
            0,
            Tile::DeltaBar(DeltaBarTile::default()),
        ))
        .with_cell(DduCell::new("x", 2, 1, Tile::Text(text)))
        .with_cell(DduCell::new("e", 2, 2, Tile::Spacer));
    assert_eq!(round_trip(&ddu).unwrap(), ddu);
}

#[test]
fn hand_written_toml_with_integer_limits_parses() {
    let text = r##"
name = "Hand"
rows = 1
columns = 2

[[cells]]
id = "bar"
row = 0
column = 0
tile = { type = "bar", binding = { raw = "RPM" }, min = 0, max = { derived = "redline_rpm" } }

[[cells]]
id = "fuel"
row = 0
column = 1
tile = { type = "value", label = "Fuel", binding = { expression = "FuelLevel * 0.264" }, colour_rules = [{ condition = "FuelLevel < 5", background = "#FF000080", flash = true }] }
"##;
    let ddu: DduDefinition = toml::from_str(text).expect("parse");
    assert!(ddu.grid_issues().is_empty());
    assert_eq!(ddu.scope, DduScope::AllCars);
    let Tile::Bar(bar) = &ddu.cells[0].tile else {
        panic!("expected a bar");
    };
    assert_eq!(bar.min, BarLimit::Fixed(0.0));
}

#[test]
fn invalid_colour_is_a_deserialisation_error() {
    let text = r#"
name = "Bad"
rows = 1
columns = 1

[[cells]]
id = "x"
row = 0
column = 0
tile = { type = "value", label = "X", binding = { raw = "x" }, colour_rules = [{ condition = "x > 0", background = "reddish" }] }
"#;
    assert!(toml::from_str::<DduDefinition>(text).is_err());
}
