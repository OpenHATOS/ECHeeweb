//! Uint8Array text codecs. Commit complete chunks as they are decoded.
//! A syntax error must leave previously written bytes intact.
use super::*;

const HEX: &[u8; 16] = b"0123456789abcdef";
const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn invalid() -> Fault {
    Fault::Native(NativeError::Syntax, "Invalid encoded bytes")
}
fn digit(x: u16) -> Js<u8> {
    char::from_u32(x.into())
        .and_then(|c| c.to_digit(16))
        .map(|n| n as u8)
        .ok_or_else(invalid)
}
fn hex(input: &[u16], out: &mut [u8]) -> Js<(usize, usize)> {
    if !input.len().is_multiple_of(2) {
        return Err(invalid());
    }
    let n = out.len().min(input.len() / 2);
    for (slot, pair) in out.iter_mut().zip(input.as_chunks::<2>().0) {
        *slot = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Ok((n * 2, n))
}

#[derive(Default, PartialEq)]
enum Last {
    #[default]
    Loose,
    Strict,
    Stop,
}

fn base64(input: &[u16], out: &mut [u8], alphabet: &[u8; 64], mode: Last) -> Js<(usize, usize)> {
    let (mut read, mut written) = (0, 0);
    let mut units = input
        .iter()
        .enumerate()
        .filter(|(_, u)| !matches!(**u, 9 | 10 | 12 | 13 | 32));
    while written < out.len() {
        let mut bits = 0u32;
        for n in 0..4 {
            let next = units.next();
            if next.is_none() || matches!(next, Some((_, 61))) {
                if next.is_none() {
                    if n == 0 {
                        return Ok((input.len(), written));
                    }
                    if mode == Last::Stop {
                        return Ok((read, written));
                    }
                    if mode == Last::Strict {
                        return Err(invalid());
                    }
                } else {
                    if n == 2 {
                        match units.next() {
                            Some((_, 61)) => (),
                            None if mode == Last::Stop => return Ok((read, written)),
                            _ => return Err(invalid()),
                        }
                    }
                    if units.next().is_some() {
                        return Err(invalid());
                    }
                }
                let extra = match n {
                    2 => 4,
                    3 => 2,
                    _ => return Err(invalid()),
                };
                if mode == Last::Strict && bits & ((1 << extra) - 1) != 0 {
                    return Err(invalid());
                }
                let size = n - 1;
                out[written..written + size]
                    .copy_from_slice(&(bits >> extra).to_be_bytes()[4 - size..]);
                return Ok((input.len(), written + size));
            }
            if n > out.len() - written {
                return Ok((read, written));
            }
            let (pos, unit) = next.ok_or(Fault::Internal)?;
            let value = alphabet
                .iter()
                .position(|c| *c as u16 == *unit)
                .ok_or_else(invalid)?;
            bits = (bits << 6) | value as u32;
            if n == 3 {
                out[written..written + 3].copy_from_slice(&bits.to_be_bytes()[1..]);
                written += 3;
                read = pos + 1;
            }
        }
    }
    Ok((read, written))
}

impl Runtime {
    fn alphabet(&mut self, options: V) -> Js<(&'static [u8; 64], Option<Key>)> {
        if options == V::Undefined {
            return Ok((STANDARD, None));
        }
        let k = options.key()?;
        let name = self.get(k, "alphabet")?;
        if name == V::Undefined || name == V::text("base64") {
            Ok((STANDARD, Some(k)))
        } else if name == V::text("base64url") {
            Ok((URL, Some(k)))
        } else {
            Err(incompatible())
        }
    }
    fn encode_bytes(&mut self, v: View, hex: bool, options: V) -> Js<V> {
        let (alphabet, pad) = if hex {
            (STANDARD, false)
        } else {
            let (abc, k) = self.alphabet(options)?;
            (
                abc,
                match k {
                    Some(k) => !self.get(k, "omitPadding")?.truth(),
                    None => true,
                },
            )
        };
        let len = v.span(self.storage(v.buffer)?).ok_or_else(incompatible)?;
        let size = if hex {
            len * 2
        } else if pad {
            len.div_ceil(3) * 4
        } else {
            (len * 4).div_ceil(3)
        };
        self.charge_text(size)?;
        let guard = self.storage(v.buffer)?.bytes.read();
        let bytes = &guard[v.start..v.start + len];
        let mut out = Vec::with_capacity(size);
        if hex {
            for &x in bytes {
                out.push(HEX[(x >> 4) as usize] as u16);
                out.push(HEX[(x & 15) as usize] as u16);
            }
        } else {
            for group in bytes.chunks(3) {
                let mut raw = [0; 4];
                raw[1..=group.len()].copy_from_slice(group);
                let bits = u32::from_be_bytes(raw);
                for i in 0..=group.len() {
                    out.push(alphabet[((bits >> (18 - 6 * i)) & 63) as usize] as u16);
                }
            }
            out.resize(size, 61);
        }
        Ok(V::String(out.into()))
    }
    pub(in super::super) fn codec(&mut self, id: &str, this: V, args: &[V]) -> Js<V> {
        let is_hex = id.ends_with("Hex");
        let target = if id.contains(".prototype.") {
            let view = self.view(this.key()?)?;
            if view.element != Some(Element::Uint8) {
                return Err(incompatible());
            }
            if id.contains(".to") {
                return self.encode_bytes(view, is_hex, arg(args, 0));
            }
            if self.immutable_view(view)? {
                return Err(incompatible());
            }
            Some(view)
        } else {
            None
        };
        let V::String(input) = arg(args, 0) else {
            return Err(incompatible());
        };
        let (abc, mode) = if is_hex {
            (STANDARD, Last::Loose)
        } else {
            let (abc, k) = self.alphabet(arg(args, 1))?;
            let name = match k {
                Some(k) => self.get(k, "lastChunkHandling")?,
                None => V::Undefined,
            };
            let mode = if name == V::Undefined || name == V::text("loose") {
                Last::Loose
            } else if name == V::text("strict") {
                Last::Strict
            } else if name == V::text("stop-before-partial") {
                Last::Stop
            } else {
                return Err(incompatible());
            };
            (abc, mode)
        };
        let mut fresh = Vec::new();
        let (read, written) = {
            let mut guard;
            let out = if let Some(v) = target {
                let store = self.storage_mut(v.buffer)?;
                let len = v.span(store).ok_or_else(incompatible)?;
                guard = store.bytes.write();
                &mut guard[v.start..v.start + len]
            } else {
                let n = if is_hex {
                    input.len() / 2
                } else {
                    input.len().div_ceil(4) * 3
                };
                fresh
                    .try_reserve_exact(n)
                    .map_err(|_| Fault::Limit("byte decoding"))?;
                fresh.resize(n, 0);
                &mut fresh[..]
            };
            if is_hex {
                hex(&input, out)?
            } else {
                base64(&input, out, abc, mode)?
            }
        };
        if target.is_none() {
            let buffer = self.allocate_buffer(written, None, false)?;
            self.storage_mut(buffer)?
                .bytes
                .write()
                .copy_from_slice(&fresh[..written]);
            return Ok(V::Object(self.attach(
                "Uint8Array",
                buffer,
                0,
                Some(written),
            )?));
        }
        let k = self.ordinary(Some(self.intrinsic("Object.prototype")?))?;
        for (name, value) in [("read", read), ("written", written)] {
            self.define_own(k, name.into(), Property::data(V::Number(value as f64)))?;
        }
        Ok(V::Object(k))
    }
}
