//! URI codecs operate on UTF-16. Decoding preserves unescaped code units,
//! including lone surrogates. Percent sequences must encode valid UTF-8.
use super::*;

fn malformed() -> Fault {
    Fault::Native(NativeError::Uri, "Malformed URI")
}

fn reserved(byte: u8) -> bool {
    b";/?:@&=+$,#".contains(&byte)
}

fn octet(text: &[u16]) -> Js<u8> {
    let [37, hi, lo, ..] = text else {
        return Err(malformed());
    };
    let digit = |unit: u16| {
        char::from_u32(u32::from(unit))
            .and_then(|c| c.to_digit(16))
            .ok_or_else(malformed)
    };
    Ok((digit(*hi)? * 16 + digit(*lo)?) as u8)
}

impl Runtime {
    pub(super) fn uri_builtin(&mut self, id: &str, value: V) -> Js<V> {
        let input = self.units(value)?;
        let whole = matches!(id, "encodeURI" | "decodeURI");
        let mut out = Vec::new();
        if id.starts_with("encode") {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            for point in char::decode_utf16(input.iter().copied()) {
                self.tick()?;
                let c = point.map_err(|_| malformed())?;
                if c.is_ascii()
                    && (c.is_ascii_alphanumeric()
                        || b"-_.!~*'()".contains(&(c as u8))
                        || whole && reserved(c as u8))
                {
                    self.append_units(&mut out, &[c as u16])?;
                    continue;
                }
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    self.append_units(
                        &mut out,
                        &[
                            37,
                            HEX[(byte >> 4) as usize] as u16,
                            HEX[(byte & 15) as usize] as u16,
                        ],
                    )?;
                }
            }
        } else {
            let mut rest = &input[..];
            while let Some(&unit) = rest.first() {
                self.tick()?;
                if unit != 37 {
                    self.append_units(&mut out, &[unit])?;
                    rest = &rest[1..];
                    continue;
                }
                let first = octet(rest)?;
                if first < 128 {
                    if whole && reserved(first) {
                        self.append_units(&mut out, &rest[..3])?;
                    } else {
                        self.append_units(&mut out, &[first as u16])?;
                    }
                    rest = &rest[3..];
                    continue;
                }
                let width = match first {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => return Err(malformed()),
                };
                let mut bytes = [first; 4];
                rest = &rest[3..];
                for next in &mut bytes[1..width] {
                    *next = octet(rest)?;
                    rest = &rest[3..];
                }
                let text = std::str::from_utf8(&bytes[..width]).map_err(|_| malformed())?;
                let point = text.chars().next().ok_or(Fault::Internal)?;
                self.append_units(&mut out, point.encode_utf16(&mut [0; 2]))?;
            }
        }
        Ok(V::String(out.into()))
    }
}
