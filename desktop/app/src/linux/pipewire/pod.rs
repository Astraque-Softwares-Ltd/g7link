// SPDX-License-Identifier: GPL-3.0-or-later
//! PipeWire's own message format ("SPA pods"), as far as a stream of pictures
//! needs it: offers of formats and buffers go out, the chosen format comes in.
//! Everything is in this computer's byte order and aligned to eight bytes.

const ID: u32 = 3;
const INT: u32 = 4;
const RECTANGLE: u32 = 10;
const FRACTION: u32 = 11;
const OBJECT: u32 = 15;
const CHOICE: u32 = 19;

/// How a choice's values are meant. The first one is always the default.
const RANGE: u32 = 1;
const ENUM: u32 = 3;
const FLAGS: u32 = 4;

/// The objects used here, and the parameter each is.
pub(super) const FORMAT_OBJECT: u32 = 0x4_0003;
pub(super) const BUFFERS_OBJECT: u32 = 0x4_0004;
pub(super) const META_OBJECT: u32 = 0x4_0005;
pub(super) const ENUM_FORMAT: u32 = 3;
pub(super) const FORMAT: u32 = 4;
pub(super) const BUFFERS: u32 = 5;
pub(super) const META: u32 = 6;

/// The keys of a format.
pub(super) const MEDIA_TYPE: u32 = 1;
pub(super) const MEDIA_SUBTYPE: u32 = 2;
pub(super) const VIDEO_FORMAT: u32 = 0x2_0001;
pub(super) const VIDEO_SIZE: u32 = 0x2_0003;
pub(super) const VIDEO_FRAMERATE: u32 = 0x2_0004;
pub(super) const VIDEO_MAX_FRAMERATE: u32 = 0x2_0005;

type Pair = (u32, u32);

pub(super) enum Value<'a> {
    Id(u32),
    Int(i32),
    /// One of these; the first is liked best.
    Ids(&'a [u32]),
    /// Any of these bits.
    Bits(i32),
    /// The best, the least and the most.
    Ints([i32; 3]),
    Rectangles([Pair; 3]),
    Fractions([Pair; 3]),
}

fn header(out: &mut Vec<u8>, size: usize, kind: u32) {
    out.extend((size as u32).to_ne_bytes());
    out.extend(kind.to_ne_bytes());
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(8), 0);
}

fn single(out: &mut Vec<u8>, kind: u32, value: &[u8]) {
    header(out, value.len(), kind);
    out.extend(value);
    pad(out);
}

/// `values` one after the other, each of them `size` bytes.
fn choice(out: &mut Vec<u8>, how: u32, kind: u32, size: usize, values: &[u8]) {
    header(out, 16 + values.len(), CHOICE);
    out.extend([how, 0].map(u32::to_ne_bytes).concat());
    header(out, size, kind);
    out.extend(values);
    pad(out);
}

/// An object of `kind`, for the parameter `id`.
pub(super) fn object(kind: u32, id: u32, properties: &[(u32, Value<'_>)]) -> Vec<u8> {
    let mut body = [kind, id].map(u32::to_ne_bytes).concat();
    let pairs = |pairs: &[Pair]| pairs.iter().flat_map(|p| [p.0, p.1]).flat_map(u32::to_ne_bytes).collect();
    for (key, value) in properties {
        body.extend([*key, 0].map(u32::to_ne_bytes).concat());
        match value {
            Value::Id(id) => single(&mut body, ID, &id.to_ne_bytes()),
            Value::Int(int) => single(&mut body, INT, &int.to_ne_bytes()),
            Value::Ids(ids) => {
                let ids = ids.first().into_iter().chain(*ids);
                let ids: Vec<u8> = ids.flat_map(|id| id.to_ne_bytes()).collect();
                choice(&mut body, ENUM, ID, 4, &ids);
            }
            Value::Bits(bits) => choice(&mut body, FLAGS, INT, 4, &bits.to_ne_bytes()),
            Value::Ints(range) => choice(&mut body, RANGE, INT, 4, &range.map(i32::to_ne_bytes).concat()),
            Value::Rectangles(range) => {
                let range: Vec<u8> = pairs(range);
                choice(&mut body, RANGE, RECTANGLE, 8, &range);
            }
            Value::Fractions(range) => {
                let range: Vec<u8> = pairs(range);
                choice(&mut body, RANGE, FRACTION, 8, &range);
            }
        }
    }
    let mut out = Vec::with_capacity(8 + body.len());
    header(&mut out, body.len(), OBJECT);
    out.extend(body);
    out
}

/// A pod at the start of `bytes`: its type and its contents.
fn pod(bytes: &[u8]) -> Option<(u32, &[u8])> {
    let (size, kind) = (number(bytes, 0)?, number(bytes, 4)?);
    Some((kind, bytes.get(8..)?.get(..size as usize)?))
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..)?.first_chunk().map(|b| u32::from_ne_bytes(*b))
}

/// The value of `key` in an object: what it is, or its default if it's
/// still a choice.
fn property(object: &[u8], key: u32) -> Option<(u32, &[u8])> {
    let (kind, body) = pod(object)?;
    if kind != OBJECT {
        return None;
    }
    let mut rest = body.get(8..)?;
    while !rest.is_empty() {
        let (kind, value) = pod(rest.get(8..)?)?;
        if number(rest, 0)? == key {
            if kind != CHOICE {
                return Some((kind, value));
            }
            let size = number(value, 8)? as usize;
            return Some((number(value, 12)?, value.get(16..)?.get(..size)?));
        }
        let next = (16 + value.len()).next_multiple_of(8);
        rest = rest.get(next..).unwrap_or_default();
    }
    None
}

pub(super) fn id(object: &[u8], key: u32) -> Option<u32> {
    property(object, key).filter(|(kind, _)| *kind == ID).and_then(|(_, value)| number(value, 0))
}

pub(super) fn rectangle(object: &[u8], key: u32) -> Option<Pair> {
    let (_, value) = property(object, key).filter(|(kind, _)| *kind == RECTANGLE)?;
    Some((number(value, 0)?, number(value, 4)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(bytes: &[u8]) -> Vec<u32> {
        bytes.as_chunks::<4>().0.iter().map(|b| u32::from_ne_bytes(*b)).collect()
    }

    #[test]
    fn an_offer_has_pipewires_layout() {
        let offer = object(
            FORMAT_OBJECT,
            ENUM_FORMAT,
            &[(MEDIA_TYPE, Value::Id(2)), (VIDEO_FORMAT, Value::Ids(&[8, 7, 12]))],
        );
        #[rustfmt::skip]
        let wanted = [
            80, OBJECT, FORMAT_OBJECT, ENUM_FORMAT,
            MEDIA_TYPE, 0, 4, ID, 2, 0,
            VIDEO_FORMAT, 0, 32, CHOICE, ENUM, 0, 4, ID, 8, 8, 7, 12,
        ];
        assert_eq!(numbers(&offer), wanted);
        let sizes = Value::Rectangles([(1920, 1080), (1, 1), (4096, 2160)]);
        let offer = object(FORMAT_OBJECT, ENUM_FORMAT, &[(VIDEO_SIZE, sizes)]);
        #[rustfmt::skip]
        let wanted = [
            64, OBJECT, FORMAT_OBJECT, ENUM_FORMAT,
            VIDEO_SIZE, 0, 40, CHOICE, RANGE, 0, 8, RECTANGLE, 1920, 1080, 1, 1, 4096, 2160,
        ];
        assert_eq!(numbers(&offer), wanted);
        assert_eq!(offer.len() % 8, 0);
        // One number takes up eight bytes all the same.
        let buffers = object(BUFFERS_OBJECT, BUFFERS, &[(6, Value::Bits(6)), (1, Value::Int(4))]);
        assert_eq!(
            numbers(&buffers),
            [
                72,
                OBJECT,
                BUFFERS_OBJECT,
                BUFFERS,
                6,
                0,
                20,
                CHOICE,
                FLAGS,
                0,
                4,
                INT,
                6,
                0,
                1,
                0,
                4,
                INT,
                4,
                0
            ]
        );
    }

    #[test]
    fn a_format_is_read_back() {
        let format = object(
            FORMAT_OBJECT,
            FORMAT,
            &[
                (MEDIA_TYPE, Value::Id(2)),
                (VIDEO_FRAMERATE, Value::Fractions([(60, 1), (0, 1), (360, 1)])),
                (VIDEO_FORMAT, Value::Ids(&[8, 7])),
                (VIDEO_SIZE, Value::Rectangles([(2560, 1440), (1, 1), (9, 9)])),
            ],
        );
        assert_eq!(id(&format, MEDIA_TYPE), Some(2));
        assert_eq!(id(&format, VIDEO_FORMAT), Some(8), "the default of a choice");
        assert_eq!(rectangle(&format, VIDEO_SIZE), Some((2560, 1440)));
        assert_eq!(id(&format, MEDIA_SUBTYPE), None);
        assert_eq!(id(&format, VIDEO_SIZE), None, "another type");
        // Cut off anywhere it's never read past its end.
        for length in 0..format.len() {
            assert_eq!(rectangle(&format[..length], VIDEO_SIZE), None);
        }
        assert_eq!(id(&object(META_OBJECT, META, &[]), MEDIA_TYPE), None);
    }
}
