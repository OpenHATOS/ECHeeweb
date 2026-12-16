//! Iterator.zip and zipKeyed share the same ordered list of open iterators.
use super::*;

#[derive(Debug, PartialEq)]
enum Mode {
    Shortest,
    Longest,
    Strict,
}

#[derive(Debug)]
struct Column {
    iter: Option<Record>,
    name: Option<Rc<str>>,
    symbol: Option<Key>,
    padding: V,
}

#[derive(Debug)]
pub(super) struct Zip {
    mode: Mode,
    keyed: bool,
    columns: Vec<Column>,
}

impl Trace for Zip {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for col in &self.columns {
            if let Some(r) = &col.iter {
                trace_pair(r, visit)
            }
            if let Some(k) = col.symbol {
                visit(k)
            }
            col.padding.trace(visit);
        }
    }
}

impl Runtime {
    pub(in super::super) fn zip_helper(&mut self, keyed: bool, args: &[V]) -> Js<V> {
        let input = arg(args, 0);
        let key = input.key()?;
        let options = arg(args, 1);
        let mut mode = Mode::Shortest;
        let mut padding = None;
        if options != V::Undefined {
            let opts = options.key()?;
            let v = self.get(opts, "mode")?;
            mode = if v == V::Undefined || v == V::text("shortest") {
                Mode::Shortest
            } else if v == V::text("longest") {
                Mode::Longest
            } else if v == V::text("strict") {
                Mode::Strict
            } else {
                return Err(invalid());
            };
            if mode == Mode::Longest {
                let v = self.get(opts, "padding")?;
                if v != V::Undefined {
                    let k = v.key()?;
                    self.temporary.push(k);
                    padding = Some(k);
                }
            }
        }
        let mut z = Zip {
            mode,
            keyed,
            columns: Vec::new(),
        };
        if keyed {
            z.collect_keys(self, key)
                .map_err(|e| z.close_error(self, e))?;
        } else {
            let outer = self.iterator(input)?;
            trace_pair(&outer, &mut |k| self.temporary.push(k));
            while let Some(value) = self.advance(&outer).map_err(|e| z.close_error(self, e))? {
                if let Err(e) = z.add(self, value, None) {
                    let error = z.close_error(self, e);
                    return Err(self.close_throw(&outer, error));
                }
            }
        }
        if let Some(pad) = padding {
            z.fill(self, pad).map_err(|e| z.close_error(self, e))?;
        }
        self.suspend(None, Op::Zip(z))
    }
}

impl Zip {
    fn add(&mut self, rt: &mut Runtime, value: V, name: Option<Rc<str>>) -> Js<()> {
        if self.columns.len() >= rt.limits.operands {
            return Err(Fault::Limit("iterator zip"));
        }
        rt.charge_slot("")?;
        let iter = rt.flattenable(value, false)?;
        trace_pair(&iter, &mut |k| rt.temporary.push(k));
        let symbol = name.as_ref().and_then(|s| rt.symbols.resolve(s));
        self.columns.push(Column {
            iter: Some(iter),
            name,
            symbol,
            padding: V::Undefined,
        });
        Ok(())
    }
    fn collect_keys(&mut self, rt: &mut Runtime, key: Key) -> Js<()> {
        let names = rt.own_keys(key)?;
        // Accessors can remove later symbols before we visit them.
        for name in &names {
            if let Some(k) = rt.symbols.resolve(name) {
                rt.temporary.push(k)
            }
        }
        for name in names {
            if rt.own(key, &name)?.is_some_and(|p| p.enumerable) {
                let v = rt.get(key, &name)?;
                if v != V::Undefined {
                    self.add(rt, v, Some(name))?
                }
            }
        }
        Ok(())
    }
    fn fill(&mut self, rt: &mut Runtime, key: Key) -> Js<()> {
        if self.keyed {
            for c in &mut self.columns {
                c.padding = rt.get(key, c.name.as_deref().ok_or(Fault::Internal)?)?;
                c.padding.trace(&mut |k| rt.temporary.push(k));
            }
            return Ok(());
        }
        let pad = rt.iterator(V::Object(key))?;
        trace_pair(&pad, &mut |k| rt.temporary.push(k));
        for col in &mut self.columns {
            let Some(v) = rt.advance(&pad)? else {
                return Ok(());
            };
            v.trace(&mut |k| rt.temporary.push(k));
            col.padding = v;
        }
        rt.close_iterator(&pad)
    }
    pub(super) fn close(&self, rt: &mut Runtime, mut completion: Js<()>) -> Js<()> {
        for r in self.columns.iter().rev().filter_map(|c| c.iter.as_ref()) {
            completion = match completion {
                Ok(()) => rt.close_iterator(r),
                Err(e) => Err(rt.close_throw(r, e)),
            };
        }
        completion
    }
    fn close_error(&self, rt: &mut Runtime, e: Fault) -> Fault {
        self.close(rt, Err(e)).err().unwrap_or(Fault::Internal)
    }
    pub(super) fn next(&mut self, rt: &mut Runtime) -> Js<Option<V>> {
        let mut values = Vec::with_capacity(self.columns.len());
        let mut any = false;
        let mut check_done = false;
        for i in 0..self.columns.len() {
            let col = &mut self.columns[i];
            let Some(iter) = col.iter.take() else {
                values.push(col.padding.clone());
                continue;
            };
            // If strict iteration starts with an exhausted input, only read
            // done on the remaining inputs. Their value getters must not run.
            let step = if check_done {
                rt.step_done(&iter)
                    .map(|done| (!done).then_some(V::Undefined))
            } else {
                rt.advance(&iter)
            };
            match step {
                Err(e) => return Err(self.close_error(rt, e)),
                Ok(Some(v)) => {
                    col.iter = Some(iter);
                    if check_done {
                        return Err(self.close_error(rt, invalid()));
                    }
                    any = true;
                    v.trace(&mut |k| rt.temporary.push(k));
                    values.push(v);
                }
                Ok(None) => match self.mode {
                    Mode::Shortest => return self.close(rt, Ok(())).map(|()| None),
                    Mode::Strict if any => return Err(self.close_error(rt, invalid())),
                    Mode::Strict => check_done = true,
                    Mode::Longest => values.push(col.padding.clone()),
                },
            }
        }
        if !any {
            return Ok(None);
        }
        if !self.keyed {
            return rt.array_of(values).map(Some);
        }
        let obj = rt.ordinary(None)?;
        for (col, v) in self.columns.iter().zip(values) {
            rt.property(obj, col.name.clone().ok_or(Fault::Internal)?, v)?;
        }
        Ok(Some(V::Object(obj)))
    }
}
