//! What a static has in memory before the program starts.

use crate::types::{Known, refused};
use std::collections::BTreeMap;
use std::ops::Range;

/// How many bytes are kept or left out together.
const PART: u64 = 1 << 12;

/// Zeros, with other bytes and pointers among them. A static may have billions of bytes, so what is still zero takes
/// neither memory here nor text.
pub(crate) struct Image {
    size: u64,
    /// The parts to which something other than zeros was written, by where they are in units of [`PART`]
    parts: BTreeMap<u64, Box<[u8]>>,
    /// The symbols whose addresses it has, by their offsets
    pointers: BTreeMap<u64, String>,
}

impl Image {
    pub(crate) fn new(size: u64) -> Self {
        Image {
            size,
            parts: BTreeMap::new(),
            pointers: BTreeMap::new(),
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.pointers.is_empty() && self.parts.values().all(|part| is_zero(part))
    }

    /// Refuses what isn't inside.
    fn check(&self, at: u64, size: u64) -> Known<()> {
        match at.checked_add(size) {
            Some(end) if end <= self.size => Ok(()),
            _ => refused("a constant is larger than its type"),
        }
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> Known<()> {
        self.check(at, bytes.len() as u64)?;
        let (mut at, mut rest) = (at, bytes);
        while !rest.is_empty() {
            let (number, start) = (at / PART, (at % PART) as usize);
            let count = rest.len().min(PART as usize - start);
            let (own, others) = rest.split_at(count);
            if self.parts.contains_key(&number) || !is_zero(own) {
                let empty = || vec![0; PART as usize].into_boxed_slice();
                self.parts.entry(number).or_insert_with(empty)[start..start + count]
                    .copy_from_slice(own);
            }
            (at, rest) = (at + count as u64, others);
        }
        Ok(())
    }

    pub(crate) fn put(&mut self, at: u64, size: u64, bits: u128) -> Known<()> {
        self.write(at, &bits.to_le_bytes()[..size as usize])
    }

    pub(crate) fn put_pointer(&mut self, at: u64, symbol: String) -> Known<()> {
        self.check(at, 8)?;
        self.pointers.insert(at, symbol);
        Ok(())
    }

    /// Puts all that another one has here.
    fn place(&mut self, at: u64, other: &Image) -> Known<()> {
        self.check(at, other.size)?;
        for (number, part) in &other.parts {
            let start = number * PART;
            let count = (other.size - start).min(PART);
            self.write(at + start, &part[..count as usize])?;
        }
        for (by, symbol) in &other.pointers {
            self.put_pointer(at + by, symbol.clone())?;
        }
        Ok(())
    }

    /// Puts this many copies of another one here, side by side, where nothing was put before. It takes no time for each copy
    /// of zeros.
    pub(crate) fn repeat(&mut self, at: u64, element: &Image, count: u64) -> Known<()> {
        let Some(size) = element.size.checked_mul(count) else {
            return refused("a constant is larger than its type");
        };
        self.check(at, size)?;
        if element.is_zero() || count == 0 {
            return Ok(());
        }
        // Many elements are single bytes, so as many as fit into a part are put together.
        let group = (PART / element.size).clamp(1, count);
        let mut together = Image::new(element.size * group);
        for index in 0..group {
            together.place(index * element.size, element)?;
        }
        for index in 0..count / group {
            self.place(at + index * together.size, &together)?;
        }
        for index in count - count % group..count {
            self.place(at + index * element.size, element)?;
        }
        Ok(())
    }

    /// Its type and its value, which is packed.
    pub(crate) fn print(&self) -> String {
        let (mut types, mut values, mut at) = (String::new(), String::new(), 0);
        let mut add = |ty: &str, value: &str| {
            let comma = if types.is_empty() { "" } else { ", " };
            types.extend([comma, ty]);
            values.extend([comma, ty, " ", value]);
        };
        for (next, symbol) in &self.pointers {
            self.print_bytes(at..*next, &mut add);
            add("ptr", symbol);
            at = next + 8;
        }
        self.print_bytes(at..self.size, &mut add);
        format!("<{{ {types} }}> <{{ {values} }}>")
    }

    /// Prints the bytes in this range, which has no pointers. All zeros side by side are one value. Of others each part is
    /// one, since LLVM keeps equal ones only once.
    fn print_bytes(&self, range: Range<u64>, add: &mut impl FnMut(&str, &str)) {
        let mut at = range.start;
        while at < range.end {
            let number = at / PART;
            let is_used = |number: &u64| self.parts.get(number).is_some_and(|part| !is_zero(part));
            let (end, value) = if is_used(&number) {
                let end = range.end.min((number + 1) * PART);
                let part = &self.parts[&number][(at % PART) as usize..][..(end - at) as usize];
                (end, string(part))
            } else {
                let mut later = self.parts.range(number..).map(|(number, _)| number);
                let end = later.find(|number| is_used(number)).map(|it| it * PART);
                let end = end.map_or(range.end, |it| it.min(range.end));
                (end, "zeroinitializer".into())
            };
            add(&format!("[{} x i8]", end - at), &value);
            at = end;
        }
    }
}

fn is_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

/// These bytes as a constant. It has no `@`, by which [`crate::modules::Record`] finds symbols.
fn string(bytes: &[u8]) -> String {
    if is_zero(bytes) {
        return "zeroinitializer".into();
    }
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let digit = |of: u8| char::from(DIGITS[usize::from(of)]);
    let mut out = String::from("c\"");
    for byte in bytes {
        if (b' '..=b'~').contains(byte) && !b"\"\\@".contains(byte) {
            out.push(char::from(*byte));
        } else {
            out.extend(['\\', digit(byte >> 4), digit(byte & 15)]);
        }
    }
    out + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(image: &Image) -> String {
        image.print()
    }

    /// An image of single bytes, each with its offset.
    fn bytes(size: u64, all: &[(u64, u8)]) -> Image {
        let mut image = Image::new(size);
        for (at, byte) in all {
            assert!(image.put(*at, 1, u128::from(*byte)).is_ok());
        }
        image
    }

    #[test]
    fn small_ones_are_one_text_between_pointers() {
        let mut image = bytes(20, &[(0, b'a'), (1, b'@'), (3, 0xff), (19, b'z')]);
        assert!(image.put_pointer(4, "@it".into()).is_ok());
        assert_eq!(
            printed(&image),
            "<{ [4 x i8], ptr, [8 x i8] }> <{ [4 x i8] c\"a\\40\\00\\FF\", ptr @it, [8 x i8] c\"\\00\\00\\00\\00\\00\\00\\00z\" }>"
        );
        assert_eq!(printed(&Image::new(0)), "<{  }> <{  }>");
        assert_eq!(
            printed(&Image::new(3)),
            "<{ [3 x i8] }> <{ [3 x i8] zeroinitializer }>"
        );
    }

    #[test]
    fn nothing_is_put_outside() {
        let mut image = Image::new(PART + 8);
        assert!(image.put(PART + 7, 2, 0).is_err());
        assert!(image.put(u64::MAX, 2, 0).is_err());
        assert!(image.put_pointer(PART + 1, "@it".into()).is_err());
        assert!(image.repeat(0, &Image::new(8), PART / 8 + 2).is_err());
        assert!(image.repeat(0, &Image::new(8), u64::MAX).is_err());
        assert!(image.is_zero());
    }

    #[test]
    fn a_zero_takes_the_place_of_another_byte() {
        let mut image = bytes(2 * PART, &[(PART - 1, 1), (PART, 2)]);
        assert!(!image.is_zero());
        assert!(image.put(PART - 1, 2, 0).is_ok());
        assert!(image.is_zero());
        assert_eq!(
            printed(&image),
            format!(
                "<{{ [{0} x i8] }}> <{{ [{0} x i8] zeroinitializer }}>",
                2 * PART
            )
        );
    }

    /// Billions of zeros take no time, no memory and no text, also around something else.
    #[test]
    fn zeros_that_repeat_are_not_written() {
        let mut inner = Image::new(1 << 20);
        assert!(inner.repeat(0, &Image::new(1), 1 << 20).is_ok());
        let mut image = Image::new(1 << 40);
        assert!(image.repeat(0, &inner, 1 << 20).is_ok());
        assert!(image.is_zero() && image.parts.is_empty());
        assert!(image.put(1 << 39, 1, 7).is_ok());
        assert_eq!(image.parts.len(), 1);
        let text = printed(&image);
        let before = format!("[{} x i8] zeroinitializer", 1u64 << 39);
        let after = format!("[{} x i8] zeroinitializer", (1u64 << 39) - PART);
        assert!(text.contains(&before) && text.contains(&after), "{text}");
        assert!(text.len() < 20_000);
    }

    #[test]
    fn copies_are_the_same_as_each_put_alone() {
        // Smaller than a part, no divisor of one, a whole part, and larger.
        for (size, count) in [
            (1, 3),
            (1, 10_000),
            (3, 5_000),
            (8, 1),
            (PART, 3),
            (PART + 5, 4),
        ] {
            let mut element = Image::new(size);
            assert!(element.put(size - 1, 1, 0xa5).is_ok());
            assert!(element.put(0, 1, 0x5a).is_ok());
            let start = 7;
            let mut image = Image::new(start + size * count + 2);
            assert!(image.repeat(start, &element, count).is_ok());
            let mut each = Image::new(start + size * count + 2);
            for index in 0..count {
                let at = start + index * size;
                assert!(each.put(at + size - 1, 1, 0xa5).is_ok());
                assert!(each.put(at, 1, 0x5a).is_ok());
            }
            assert_eq!(printed(&image), printed(&each), "{count} of {size}");
        }
    }

    #[test]
    fn pointers_repeat_too() {
        let mut element = Image::new(16);
        assert!(element.put_pointer(8, "@it".into()).is_ok());
        let mut image = Image::new(48);
        assert!(image.repeat(0, &element, 3).is_ok());
        assert!(!image.is_zero());
        let offsets: Vec<u64> = image.pointers.keys().copied().collect();
        assert_eq!(offsets, [8, 24, 40]);
    }
}
