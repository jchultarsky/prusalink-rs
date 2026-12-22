//! Safety checks for the files in `examples/gcode`, which people run on real printers.

use std::path::Path;

/// The value of parameter `letter`, such as 40 for `X` in `G1 X40 Y0`.
fn param(line: &str, letter: char) -> Option<f64> {
    line.split_whitespace()
        .skip(1)
        .find_map(|word| word.strip_prefix(letter))
        .and_then(|value| value.parse().ok())
}

/// Checks one file: model check before any motion, moves inside a MINI's volume,
/// temperatures within the limits, and everything switched off at the end.
fn check(name: &str, max_nozzle: f64, max_bed: f64, extrudes: bool) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/gcode")
        .join(name);
    let text = std::fs::read_to_string(path).unwrap();
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.split(';').next().unwrap().trim())
        .filter(|l| !l.is_empty())
        .collect();

    let position = |wanted: &str| {
        lines
            .iter()
            .position(|l| *l == wanted || l.starts_with(&format!("{wanted} ")))
    };
    let model_check = position("M862.3 P \"MINI\"").expect("checks the printer model");
    let homing = position("G28").expect("homes");
    let first_move = position("G1").expect("moves");
    assert!(model_check < homing && homing < first_move, "{name}: order");

    let (mut nozzle, mut bed) = (None, None);
    for line in &lines {
        match line.split_whitespace().next().unwrap() {
            "G0" | "G1" | "G2" | "G3" => {
                // The slicer's intro line runs along the front edge, at Y-2.
                for (axis, min) in [('X', 0.0), ('Y', -2.0), ('Z', 0.0)] {
                    if let Some(at) = param(line, axis) {
                        assert!((min..=180.0).contains(&at), "{name}: {line}");
                    }
                }
                assert!(extrudes || param(line, 'E').is_none(), "{name}: {line}");
            }
            "M104" | "M109" => nozzle = param(line, 'S').or(param(line, 'R')),
            "M140" | "M190" => bed = param(line, 'S').or(param(line, 'R')),
            _ => continue,
        }
        assert!(nozzle.unwrap_or(0.0) <= max_nozzle, "{name}: {line}");
        assert!(bed.unwrap_or(0.0) <= max_bed, "{name}: {line}");
    }
    assert_eq!((nozzle, bed), (Some(0.0), Some(0.0)), "{name}: heaters off");
    assert!(lines.contains(&"M84"), "{name}: motors off");
    assert_eq!(lines.last(), Some(&"M73 P100 R0"), "{name}: progress");
}

#[test]
fn motion_test_never_heats() {
    check("motion-test.gcode", 0.0, 0.0, false);
}

#[test]
fn heat_test_stays_lukewarm() {
    check("heat-test.gcode", 50.0, 40.0, false);
}

#[test]
fn small_print_uses_pla_temperatures() {
    check("small-print.gcode", 215.0, 60.0, true);
}
