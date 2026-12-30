//! Reads the shape of a print from its G-code, plain or binary (`.bgcode`).
//!
//! The binary format is described at <https://github.com/prusa3d/libbgcode>. The files come
//! from the network, so damaged ones must neither panic nor use unlimited memory: whatever
//! could be read up to the damage is used.

use std::collections::BTreeMap;

/// More text than this in one block is damage. `PrusaSlicer` writes blocks of 64 KiB.
const MAX_BLOCK: usize = 16 << 20;

/// More lines than this are left out.
const MAX_SEGMENTS: usize = 6_000_000;

/// A straight line of plastic, in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Segment {
    pub(super) from: [f32; 2],
    pub(super) to: [f32; 2],
    /// Height of the layer's top.
    pub(super) z: f32,
}

/// What a print file says about the print.
#[derive(Debug, Default)]
pub(super) struct Print {
    pub(super) segments: Vec<Segment>,
    /// The filament's color, if the slicer knew it.
    pub(super) color: Option<[u8; 3]>,
    /// How high the print is when the printer reports a percentage.
    pub(super) levels: BTreeMap<u8, f32>,
}

/// Read a print file.
pub(super) fn read(file: &[u8]) -> Print {
    let mut reader = Reader::default();
    if file.starts_with(b"GCDE") {
        read_binary(file, &mut reader);
    } else {
        reader.text(file);
    }
    reader.finish()
}

// ----- binary files -----------------------------------------------------------------------

/// Takes values off the front of a byte slice.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn size(&mut self) -> Option<usize> {
        let size = u32::from_le_bytes(self.take(4)?.try_into().ok()?);
        usize::try_from(size).ok()
    }
}

/// Returns `None` where the file ends, or is damaged.
fn read_binary(file: &[u8], reader: &mut Reader) -> Option<()> {
    const GCODE: u16 = 1;
    const THUMBNAIL: u16 = 5;

    let mut file = Bytes(file);
    file.take(8)?; // "GCDE" and the version
    let checksum = if file.u16()? == 0 { 0 } else { 4 };
    loop {
        let kind = file.u16()?;
        let compression = file.u16()?;
        let full = file.size()?;
        let stored = if compression == 0 { full } else { file.size()? };
        let encoding = file.u16()?;
        if kind == THUMBNAIL {
            file.take(4)?; // width and height
        }
        let data = file.take(stored)?;
        file.take(checksum)?;
        if kind == THUMBNAIL || full > MAX_BLOCK {
            continue;
        }
        let data = match compression {
            0 => data.to_vec(),
            1 => miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, full).ok()?,
            2 => heatshrink(data, 11, 4, full),
            3 => heatshrink(data, 12, 4, full),
            _ => return None,
        };
        match (kind, encoding) {
            (GCODE, 0) => reader.text(&data),
            (GCODE, _) => reader.text(&meatpack(&data)),
            _ => reader.metadata(&data),
        }
    }
}

/// Undo [heatshrink](https://github.com/atomicobject/heatshrink) compression.
fn heatshrink(data: &[u8], window: u32, lookahead: u32, full: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(full);
    let mut bytes = data.iter();
    let (mut held, mut count) = (0_u32, 0);
    let mut bits = |n: u32| {
        while count < n {
            held = held << 8 | u32::from(*bytes.next()?);
            count += 8;
        }
        count -= n;
        Some(held >> count & ((1 << n) - 1))
    };
    while out.len() < full {
        let Some(literal) = bits(1) else { break };
        if literal == 1 {
            let Some(byte) = bits(8) else { break };
            out.push(byte.to_le_bytes()[0]);
        } else {
            let (Some(back), Some(len)) = (bits(window), bits(lookahead)) else {
                break;
            };
            for _ in 0..=len {
                // Before the start, the window holds zeros.
                let at = out.len().checked_sub(back as usize + 1);
                out.push(at.map_or(0, |at| out[at]));
            }
        }
    }
    out.truncate(full);
    out
}

/// Undo [`MeatPack`](https://github.com/scottmudge/OctoPrint-MeatPack), which stores common
/// characters in half a byte.
fn meatpack(data: &[u8]) -> Vec<u8> {
    const SIGNAL: u8 = 0xff;
    const FULL: u8 = 0xf;

    let mut out = Vec::with_capacity(data.len() * 2);
    let (mut packing, mut no_spaces) = (false, false);
    let mut bytes = data.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        if byte == SIGNAL && bytes.peek() == Some(&SIGNAL) {
            bytes.next();
            match bytes.next() {
                Some(251) => packing = true,
                Some(250) => packing = false,
                Some(249) => (packing, no_spaces) = (false, false),
                Some(247) => no_spaces = true,
                Some(246) => no_spaces = false,
                _ => {}
            }
        } else if packing {
            for half in [byte & 0xf, byte >> 4] {
                if half == FULL {
                    out.extend(bytes.next());
                } else if half == 11 && no_spaces {
                    out.push(b'E');
                } else {
                    out.push(b"0123456789. \nGX"[usize::from(half)]);
                }
            }
        } else {
            out.push(byte);
        }
    }
    out
}

// ----- G-code -----------------------------------------------------------------------------

#[derive(Default)]
struct Reader {
    print: Print,
    /// The start of a line that continues in the next block.
    partial: Vec<u8>,
    at: [f32; 4],
    relative: bool,
    relative_e: bool,
    /// The current line type isn't part of the model.
    extra: bool,
    /// Height of the last line of plastic that belongs to the model.
    height: f32,
}

impl Reader {
    fn finish(mut self) -> Print {
        let last = std::mem::take(&mut self.partial);
        self.line(&last);
        self.print
    }

    fn metadata(&mut self, text: &[u8]) {
        for line in String::from_utf8_lossy(text).lines() {
            self.setting(line);
        }
    }

    /// Look for the color in a `name=value` line. The extruder's color wins, as in the slicer.
    fn setting(&mut self, line: &str) {
        let Some((name, value)) = line.split_once('=') else {
            return;
        };
        let name = name.trim();
        if name == "extruder_colour" || name == "filament_colour" {
            // One color per extruder.
            let color = value.split(';').next().and_then(hex_color);
            if name == "extruder_colour" {
                self.print.color = color.or(self.print.color);
            } else {
                self.print.color = self.print.color.or(color);
            }
        }
    }

    fn text(&mut self, text: &[u8]) {
        let mut lines = text.split(|b| *b == b'\n');
        // `split` always returns something. What follows the last line break is unfinished.
        self.partial.extend(lines.next().unwrap_or_default());
        for line in lines {
            let whole = std::mem::replace(&mut self.partial, line.to_vec());
            self.line(&whole);
        }
    }

    fn line(&mut self, line: &[u8]) {
        if let Some(comment) = line.strip_prefix(b";") {
            if let Some(kind) = comment.strip_prefix(b"TYPE:") {
                let kind = String::from_utf8_lossy(kind).to_lowercase();
                self.extra = ["custom", "skirt", "brim", "support", "wipe tower"]
                    .iter()
                    .any(|extra| kind.contains(extra));
            } else if comment.windows(7).any(|w| w == b"_colour") {
                self.setting(&String::from_utf8_lossy(comment));
            }
            return;
        }
        let code = line.split(|b| *b == b';').next().unwrap_or_default();
        let Some((letter, number, rest)) = word(code) else {
            return;
        };
        #[allow(clippy::cast_possible_truncation)]
        match (letter, number as i32) {
            (b'G', 0 | 1) => self.travel(rest, None),
            (b'G', 2) => self.travel(rest, Some(-1.0)),
            (b'G', 3) => self.travel(rest, Some(1.0)),
            (b'G', 90) => (self.relative, self.relative_e) = (false, false),
            (b'G', 91) => (self.relative, self.relative_e) = (true, true),
            (b'M', 82) => self.relative_e = false,
            (b'M', 83) => self.relative_e = true,
            (b'G', 92) => {
                for (axis, value) in Words(rest) {
                    if let Some(axis) = axis_index(axis) {
                        self.at[axis] = value;
                    }
                }
            }
            (b'M', 73) =>
            {
                #[allow(clippy::cast_sign_loss)]
                for (_, percent) in Words(rest).filter(|w| w.0 == b'P') {
                    let percent = percent.clamp(0.0, 100.0) as u8;
                    self.print.levels.entry(percent).or_insert(self.height);
                }
            }
            _ => {}
        }
    }

    /// A move, along an arc if there is a direction to `turn`.
    fn travel(&mut self, rest: &[u8], turn: Option<f32>) {
        let from = self.at;
        let mut center = [0.0; 2];
        for (letter, value) in Words(rest) {
            match (letter, axis_index(letter)) {
                (_, Some(axis)) => {
                    let relative = if axis == 3 {
                        self.relative_e
                    } else {
                        self.relative
                    };
                    self.at[axis] = if relative { from[axis] + value } else { value };
                }
                (b'I', _) => center[0] = value,
                (b'J', _) => center[1] = value,
                _ => {}
            }
        }
        let (start, end) = ([from[0], from[1]], [self.at[0], self.at[1]]);
        let z = self.at[2];
        #[allow(clippy::float_cmp)]
        let still = start == end && turn.is_none();
        if self.extra || still || self.at[3] <= from[3] || !self.at.iter().all(|v| v.is_finite()) {
            return;
        }
        self.height = z;
        let mut last = start;
        if let Some(turn) = turn {
            let radius = center[0].hypot(center[1]);
            let middle = [start[0] + center[0], start[1] + center[1]];
            let begin = (-center[1]).atan2(-center[0]);
            let sweep = ((end[1] - middle[1]).atan2(end[0] - middle[0]) - begin) * turn;
            let mut sweep = sweep.rem_euclid(std::f32::consts::TAU);
            if sweep < 1e-4 {
                sweep = std::f32::consts::TAU;
            }
            for step in 1_u8..16 {
                let angle = begin + turn * sweep * f32::from(step) / 16.0;
                let next = [
                    middle[0] + radius * angle.cos(),
                    middle[1] + radius * angle.sin(),
                ];
                self.segment(last, next, z);
                last = next;
            }
        }
        self.segment(last, end, z);
    }

    fn segment(&mut self, from: [f32; 2], to: [f32; 2], z: f32) {
        if self.print.segments.len() < MAX_SEGMENTS {
            self.print.segments.push(Segment { from, to, z });
        }
    }
}

fn axis_index(letter: u8) -> Option<usize> {
    b"XYZE".iter().position(|axis| *axis == letter)
}

/// `#RRGGBB`
fn hex_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().trim_matches('"').strip_prefix('#')?;
    let value = u32::from_str_radix(digits.get(..6)?, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b])
}

/// The first letter with a number, such as `X12.5`, and what follows. Binary files leave out
/// the spaces.
fn word(text: &[u8]) -> Option<(u8, f32, &[u8])> {
    let start = text.iter().position(u8::is_ascii_alphabetic)?;
    let rest = &text[start + 1..];
    let len = rest
        .iter()
        .position(|b| !matches!(b, b'0'..=b'9' | b'.' | b'-' | b'+'))
        .unwrap_or(rest.len());
    let number = std::str::from_utf8(&rest[..len]).ok()?;
    Some((text[start], number.parse().unwrap_or(0.0), &rest[len..]))
}

struct Words<'a>(&'a [u8]);

impl Iterator for Words<'_> {
    type Item = (u8, f32);

    fn next(&mut self) -> Option<Self::Item> {
        let (letter, number, rest) = word(self.0)?;
        self.0 = rest;
        Some((letter, number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    fn block(kind: u16, compression: u16, encoding: u16, full: usize, data: &[u8]) -> Vec<u8> {
        let mut block = [kind.to_le_bytes(), compression.to_le_bytes()].concat();
        block.extend(u32::try_from(full).unwrap().to_le_bytes());
        if compression != 0 {
            block.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
        }
        block.extend(encoding.to_le_bytes());
        block.extend(data);
        block.extend([0; 4]);
        block
    }

    #[test]
    fn plain_gcode_gives_lines_color_and_levels() {
        let print = read(
            b"M83\n;TYPE:Custom\nG1 X50 E9\n;TYPE:Perimeter\nM73 P0 R9\nG1 Z.2\nG1 X10 Y0\n\
              G1 X20 E1 ; a wall\nG1 X30\nG1 X30 E-1\nM73 P50 R4\nG1 Z.4\nG1 X20 Y5 E.5\n\
              M73 Q90 S1\n; filament_colour = #FF8000;#000000\nM73 P100 R0",
        );
        let line = |from, to, z| Segment { from, to, z };
        assert_eq!(
            print.segments,
            [
                line([10.0, 0.0], [20.0, 0.0], 0.2),
                line([30.0, 0.0], [20.0, 5.0], 0.4)
            ]
        );
        assert_eq!(print.color, Some([255, 128, 0]));
        assert_eq!(
            print.levels,
            BTreeMap::from([(0, 0.0), (50, 0.2), (100, 0.4)])
        );
    }

    #[test]
    fn absolute_extrusion_and_positions_are_followed() {
        let print = read(b"G1 X1 E5\nG1 X2 E5\nG92 E0\nG1 X3 E1\nG91\nG1 X1 E1\n");
        let ends: Vec<f32> = print.segments.iter().map(|s| s.to[0]).collect();
        assert_eq!(ends, [1.0, 3.0, 4.0]);
    }

    #[test]
    fn arcs_bulge() {
        // Half a circle from (0, 0) to (2, 0), counterclockwise: through (1, -1).
        let print = read(b"M83\nG3 X2 Y0 I1 J0 E1\n");
        let low = print.segments.iter().map(|s| s.to[1]).fold(0.0, f32::min);
        assert!((low + 1.0).abs() < 0.01, "{low}");
        assert_eq!(print.segments.last().unwrap().to, [2.0, 0.0]);
    }

    #[test]
    fn binary_files_are_unpacked() {
        // "G1X12E3\n" packed without spaces, after the commands that switch that on.
        let packed = [
            0xff, 0xff, 251, 0xff, 0xff, 247, 0x1d, 0x1e, 0xb2, 0xc3, 0xff, 0xff, 250, b';', b'\n',
        ];
        // Each byte as a literal: a one, then its eight bits.
        let mut bits = String::new();
        for byte in packed {
            write!(bits, "1{byte:08b}").unwrap();
        }
        while bits.len() % 8 != 0 {
            bits.push('0');
        }
        let shrunk: Vec<u8> = (0..bits.len() / 8)
            .map(|i| u8::from_str_radix(&bits[i * 8..i * 8 + 8], 2).unwrap())
            .collect();
        let settings = b"filament_colour=#102030\nextruder_colour=\"\"\n";
        let deflated = miniz_oxide::deflate::compress_to_vec_zlib(settings, 6);

        let mut file = b"GCDE\x01\0\0\0\x01\0".to_vec();
        file.extend(block(2, 1, 0, settings.len(), &deflated));
        file.extend(block(1, 0, 0, 4, b"M83\n"));
        file.extend(block(1, 3, 2, packed.len(), &shrunk));
        let print = read(&file);
        assert_eq!(print.color, Some([16, 32, 48]));
        assert_eq!(print.segments.len(), 1);
        assert_eq!(print.segments[0].to, [12.0, 0.0]);

        // Damage anywhere is no reason to panic.
        for len in 0..file.len() {
            read(&file[..len]);
            let mut damaged = file.clone();
            damaged[len] ^= 0xff;
            read(&damaged);
        }
    }

    #[test]
    fn heatshrink_repeats_earlier_text() {
        // The literal "a", then: go back 1, copy 4.
        let bits = "1_01100001_0_00000000000_0011_0000000".replace('_', "");
        let data: Vec<u8> = (0..bits.len() / 8)
            .map(|i| u8::from_str_radix(&bits[i * 8..i * 8 + 8], 2).unwrap())
            .collect();
        assert_eq!(heatshrink(&data, 11, 4, 5), b"aaaaa");
    }
}
