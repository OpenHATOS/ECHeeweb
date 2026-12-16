//! Nonmoving arena for a tracing mark and sweep collector.
//!
//! An object keeps its slot until a collection frees it. A [`Key`] holds an
//! arena identity, a slot index and the slot generation. A key to a freed
//! object therefore never matches the object that later reuses the slot.
//! The arena refuses keys from other arenas.
//!
//! Marking uses an explicit worklist and sweeping uses a loop, so neither
//! recurses. A long chain of objects cannot overflow the call stack. Values
//! hold keys, not owned references, so dropping the arena is not recursive
//! either. A `Trace` implementation must not own a recursive structure of
//! its own.

use std::sync::atomic::{AtomicU64, Ordering};

/// Source of arena identities. Each arena takes a distinct value, so a key
/// from one arena never matches another arena. The counter holds no object
/// data. It would need 2^64 arenas to wrap.
static NEXT_ARENA: AtomicU64 = AtomicU64::new(0);

/// A handle to one object in one arena. A key does not keep its object
/// alive. Only roots and keys reached by tracing keep an object alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Key {
    /// The identity of the arena that issued this key.
    arena: u64,
    /// The slot index in that arena.
    index: usize,
    /// The slot generation at allocation time.
    generation: u64,
}

impl Key {
    // String keys escape a zero code unit as two zeroes, so this prefix
    // cannot collide with a user string. Never expose it as a property name.
    pub(super) fn symbol_name(self) -> String {
        format!("\0S{}:{}:{}", self.arena, self.index, self.generation)
    }
}

/// A value that holds keys to other objects of the same arena.
pub(super) trait Trace {
    /// Call `visit` once for each key that this value holds.
    fn trace(&self, visit: &mut dyn FnMut(Key));

    /// Weak maps retain their values only when the key is independently live.
    fn ephemerons(&self, _visit: &mut dyn FnMut(Key, Key)) {}
    fn has_weak_edges(&self) -> bool {
        false
    }
    fn clear_dead(&mut self, _live: &dyn Fn(Key) -> bool) {}
}

struct Slot<T> {
    realm: usize,
    /// The number of times this slot has been freed. A key matches the
    /// slot only when its generation equals this value.
    generation: u64,
    /// `None` when the slot is vacant.
    value: Option<T>,
    /// Static roots stay marked. Sweep clears marks on other survivors.
    marked: bool,
    // All intrinsics remain roots until realm teardown. At installation
    // we verify which of them only reference other permanent roots.
    permanent: bool,
    static_edges: bool,
}

/// A bounded arena of `T` objects. The bound counts live objects, not slots.
pub(super) struct Arena<T: Trace> {
    pub(super) realm: usize,
    // Conditional edges. Reaching a child realm's first object keeps its
    // environment and intrinsic table alive, even after global mutations.
    realm_roots: Vec<Vec<Key>>,
    id: u64,
    limit: usize,
    live: usize,
    slots: Vec<Slot<T>>,
    // Each live slot appears once, except permanent roots whose edges
    // only reach permanent roots. A mutable borrow ends this exemption.
    tracked: Vec<usize>,
    /// Vacant slots that can be reused. A slot whose generation is exhausted
    /// is not in this list, so it is never reused.
    free: Vec<usize>,
}

impl<T: Trace> Arena<T> {
    pub(super) fn capacity(&self) -> usize {
        self.limit
    }

    // The fixed realm intrinsics are permanent roots. Reserve their exact
    // cost separately from the script's allocation budget.
    pub(super) fn intrinsic(&mut self, value: T) -> Option<Key> {
        // Only the initial realm has a fixed installation allowance.
        // Script-created realms consume the same budget as other objects.
        if self.realm == 0 {
            self.limit = self.limit.saturating_add(1);
        }
        let key = self.alloc(value)?;
        self.slots[key.index].permanent = self.realm == 0;
        Some(key)
    }

    pub(super) fn finish_install(&mut self) {
        for i in 0..self.slots.len() {
            let slot = &self.slots[i];
            if !slot.permanent {
                continue;
            }
            if let Some(value) = slot.value.as_ref() {
                let mut fixed = !value.has_weak_edges();
                value.trace(&mut |key| {
                    fixed &= self.index_of(key).is_some_and(|j| self.slots[j].permanent);
                });
                self.slots[i].static_edges = fixed;
                self.slots[i].marked = fixed;
            }
        }
        self.tracked.retain(|&i| !self.slots[i].static_edges);
    }

    /// Create an empty arena that holds at most `limit` live objects.
    pub(super) fn new(limit: usize) -> Self {
        let id = NEXT_ARENA.fetch_add(1, Ordering::Relaxed);
        Self {
            realm: 0,
            realm_roots: Vec::new(),
            id,
            limit,
            live: 0,
            slots: Vec::new(),
            tracked: Vec::new(),
            free: Vec::new(),
        }
    }

    /// Store `value` and return its key. Return `None` when the arena already
    /// holds `limit` live objects. Collect the arena and try again.
    pub(super) fn alloc(&mut self, value: T) -> Option<Key> {
        if self.live >= self.limit {
            return None;
        }
        let index = match self.free.pop() {
            Some(index) => index,
            None => {
                self.slots.push(Slot {
                    realm: self.realm,
                    generation: 0,
                    value: None,
                    marked: false,
                    permanent: false,
                    static_edges: false,
                });
                self.slots.len() - 1
            }
        };
        self.tracked.push(index);
        let slot = &mut self.slots[index];
        debug_assert!(slot.value.is_none(), "free list named a live slot");
        slot.realm = self.realm;
        slot.value = Some(value);
        self.live += 1;
        Some(Key {
            arena: self.id,
            index,
            generation: slot.generation,
        })
    }

    pub(super) fn set_realm(&mut self, key: Key, id: usize) {
        debug_assert!(self.index_of(key).is_some());
        self.slots[key.index].realm = id;
    }

    pub(super) fn install_realm(&mut self, id: usize, roots: Vec<Key>) {
        if self.realm_roots.len() <= id {
            self.realm_roots.resize_with(id + 1, Vec::new);
        }
        self.realm_roots[id] = roots;
    }

    pub(super) fn realm_of(&self, key: Key) -> Option<usize> {
        self.index_of(key).map(|i| self.slots[i].realm)
    }

    /// Return the object for `key`, or `None` if the key is stale or from
    /// another arena.
    pub(super) fn get(&self, key: Key) -> Option<&T> {
        let index = self.index_of(key)?;
        self.slots[index].value.as_ref()
    }

    /// Return the object for `key` for mutation, or `None` if the key is
    /// stale or from another arena.
    pub(super) fn get_mut(&mut self, key: Key) -> Option<&mut T> {
        let index = self.index_of(key)?;
        // A script can add any edge through a mutable reference. Always
        // trace that object in full from this point on.
        if self.slots[index].static_edges {
            self.tracked.push(index);
            self.slots[index].static_edges = false;
        }
        self.slots[index].value.as_mut()
    }

    /// Return the number of live objects.
    pub(super) fn len(&self) -> usize {
        self.live
    }

    /// Free every object that the roots do not reach through `Trace`, and
    /// return how many objects were freed. Roots and traced keys that are not
    /// live keys of this arena are ignored. An object that reaches itself, or
    /// a cycle of objects, is freed when no root reaches it.
    pub(super) fn collect(&mut self, roots: impl IntoIterator<Item = Key>) -> usize {
        self.mark(roots);
        self.sweep()
    }

    /// Return the slot index that `key` names, if the key is live here.
    fn index_of(&self, key: Key) -> Option<usize> {
        if key.arena != self.id {
            return None;
        }
        let slot = self.slots.get(key.index)?;
        (slot.generation == key.generation && slot.value.is_some()).then_some(key.index)
    }

    /// Mark every object that the roots reach. This loop uses an explicit
    /// worklist, so a deep chain does not recurse.
    fn mark(&mut self, roots: impl IntoIterator<Item = Key>) {
        // A trace that unwound during an earlier collection may have left
        // marks set. Clear them before this collection starts.
        let mut worklist = Vec::new();
        for &i in &self.tracked {
            let slot = &mut self.slots[i];
            slot.marked = slot.permanent;
            if slot.permanent {
                worklist.push(i)
            }
        }

        let mut children: Vec<Key> = Vec::new();
        // Index conditional edges by key. A key can become reachable
        // through another map, so a single pass over the maps is insufficient.
        let mut pending = std::collections::HashMap::<usize, Vec<Key>>::new();
        let mut weak = Vec::new();
        for key in roots {
            if let Some(index) = self.index_of(key) {
                self.mark_slot(index, &mut worklist);
            }
        }
        let mut reached = vec![false; self.realm_roots.len()];
        while let Some(index) = worklist.pop() {
            children.clear();
            let realm = self.slots[index].realm;
            if realm != 0 && !reached[realm] {
                reached[realm] = true;
                children.extend_from_slice(&self.realm_roots[realm]);
            }
            if let Some(value) = &self.slots[index].value {
                value.trace(&mut |key: Key| children.push(key));
                if value.has_weak_edges() {
                    weak.push(index);
                    value.ephemerons(&mut |key, child| {
                        if let Some(slot) = self.index_of(key) {
                            if self.slots[slot].marked {
                                children.push(child)
                            } else {
                                pending.entry(slot).or_default().push(child)
                            }
                        }
                    });
                }
                if let Some(waiting) = pending.remove(&index) {
                    children.extend(waiting)
                }
            }
            for key in children.drain(..) {
                if let Some(child) = self.index_of(key) {
                    self.mark_slot(child, &mut worklist);
                }
            }
        }
        for (roots, live) in self.realm_roots.iter_mut().zip(reached) {
            if !live {
                *roots = Vec::new();
            }
        }
        if !weak.is_empty() {
            // Clear weak edges before a dead generation can be reused.
            let live: Vec<_> = self
                .slots
                .iter()
                .map(|slot| slot.marked.then_some(slot.generation))
                .collect();
            let arena = self.id;
            for index in weak {
                if let Some(value) = self.slots[index].value.as_mut() {
                    value.clear_dead(&|k| {
                        k.arena == arena && live.get(k.index) == Some(&Some(k.generation))
                    });
                }
            }
        }
    }

    /// Mark one slot and queue it for tracing. A slot that is already marked
    /// is not queued again. This check also stops cycles.
    fn mark_slot(&mut self, index: usize, worklist: &mut Vec<usize>) {
        let slot = &mut self.slots[index];
        if !slot.marked {
            slot.marked = true;
            worklist.push(index);
        }
    }

    /// Free every unmarked live slot, clear the marks of the survivors, and
    /// return the number of freed objects.
    fn sweep(&mut self) -> usize {
        let mut reclaimed = 0;
        let slots = &mut self.slots;
        let free = &mut self.free;
        self.tracked.retain(|&index| {
            let slot = &mut slots[index];
            debug_assert!(slot.value.is_some() && !slot.static_edges);
            if slot.marked {
                slot.marked = false;
                return true;
            }
            slot.value = None;
            reclaimed += 1;
            // A slot whose generation is exhausted is retired. It is not
            // reused, so no old key can match it again.
            if let Some(next) = slot.generation.checked_add(1) {
                slot.generation = next;
                free.push(index);
            }
            false
        });
        self.live -= reclaimed;
        reclaimed
    }
}

#[cfg(test)]
mod tests {
    use super::{Arena, Key, Trace};
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    /// Number of objects in the deep chain tests. Large enough to overflow
    /// the call stack if tracing recursed.
    const CHAIN: usize = 200_000;

    #[derive(Debug)]
    struct Node {
        edges: Vec<Key>,
        /// When set, the next trace panics. This tests an unwinding trace.
        fail_once: Cell<bool>,
    }

    impl Trace for Node {
        fn trace(&self, visit: &mut dyn FnMut(Key)) {
            if self.fail_once.replace(false) {
                panic!("trace failed on purpose");
            }
            for &key in &self.edges {
                visit(key);
            }
        }
    }

    #[test]
    fn permanent_roots_trace_script_edges_after_mutation() {
        let mut arena = Arena::new(3);
        let leaf = arena.alloc(node(vec![])).unwrap();
        let a = arena.intrinsic(node(vec![leaf])).unwrap();
        let b = arena.intrinsic(node(vec![a])).unwrap();
        arena.finish_install();
        assert_eq!(arena.collect([]), 0);
        let v = arena.alloc(node(vec![])).unwrap();
        arena.get_mut(b).unwrap().edges.push(v);
        assert_eq!(arena.collect([]), 0);
        assert!(arena.get(v).is_some());
        arena.get_mut(b).unwrap().edges.clear();
        assert_eq!(arena.collect([]), 1);
        assert!(arena.get(leaf).is_some());
    }

    #[test]
    fn static_roots_rejoin_tracking_once_and_vacant_slots_leave_it() {
        let mut arena = Arena::new(1);
        let a = arena.intrinsic(node(vec![])).unwrap();
        let b = arena.intrinsic(node(vec![a])).unwrap();
        arena.finish_install();
        assert!(arena.tracked.is_empty());
        assert_eq!(arena.collect([b]), 0);
        let old = arena.alloc(node(vec![a])).unwrap();
        assert_eq!(arena.collect([]), 1);
        assert!(arena.tracked.is_empty());
        let live = arena.alloc(node(vec![])).unwrap();
        assert_eq!(old.index, live.index);
        arena.get_mut(a).unwrap().edges.push(live);
        arena.get_mut(a).unwrap().edges.push(old);
        assert_eq!(arena.tracked.len(), 2);
        assert_eq!(arena.collect([]), 0);
        arena.get_mut(a).unwrap().edges.clear();
        assert_eq!(arena.collect([]), 1);
        assert_eq!(arena.tracked, [a.index]);
        assert!(arena.get(b).is_some());
    }

    fn node(edges: Vec<Key>) -> Node {
        Node {
            edges,
            fail_once: Cell::new(false),
        }
    }

    /// Build a chain of `len` objects. Each object holds the next one.
    fn chain(arena: &mut Arena<Node>, len: usize) -> Vec<Key> {
        let keys: Vec<Key> = (0..len)
            .map(|_| arena.alloc(node(Vec::new())).unwrap())
            .collect();
        for pair in keys.windows(2) {
            arena.get_mut(pair[0]).unwrap().edges.push(pair[1]);
        }
        keys
    }

    #[test]
    fn alloc_refuses_past_the_live_limit() {
        let mut arena = Arena::new(2);
        let a = arena.alloc(node(vec![])).unwrap();
        let b = arena.alloc(node(vec![])).unwrap();
        assert!(arena.alloc(node(vec![])).is_none());
        assert_eq!(arena.len(), 2);
        assert!(arena.get(a).is_some());
        assert!(arena.get(b).is_some());
    }

    #[test]
    fn zero_limit_refuses_every_allocation() {
        let mut arena: Arena<Node> = Arena::new(0);
        assert!(arena.alloc(node(vec![])).is_none());
        assert_eq!(arena.len(), 0);
    }

    #[test]
    fn collect_frees_capacity_for_a_new_allocation() {
        let mut arena = Arena::new(1);
        let _a = arena.alloc(node(vec![])).unwrap();
        assert!(arena.alloc(node(vec![])).is_none());
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 1);
        assert!(arena.alloc(node(vec![])).is_some());
    }

    #[test]
    fn get_and_get_mut_return_the_stored_value() {
        let mut arena = Arena::new(2);
        let a = arena.alloc(node(vec![])).unwrap();
        arena.get_mut(a).unwrap().edges.push(a);
        assert_eq!(arena.get(a).unwrap().edges, vec![a]);
    }

    #[test]
    fn freed_slot_is_reused_with_a_new_generation() {
        let mut arena = Arena::new(4);
        let first = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 1);
        let slots_before = arena.slots.len();
        let second = arena.alloc(node(vec![])).unwrap();
        assert_eq!(second.index, first.index);
        assert_ne!(second.generation, first.generation);
        assert_ne!(second, first);
        assert_eq!(arena.slots.len(), slots_before);
        assert!(arena.get(second).is_some());
    }

    #[test]
    fn stale_key_is_refused_after_the_slot_is_reused() {
        let mut arena = Arena::new(4);
        let old = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 1);
        let fresh = arena.alloc(node(vec![])).unwrap();
        assert_eq!(fresh.index, old.index);
        assert!(arena.get(old).is_none());
        assert!(arena.get_mut(old).is_none());
        assert!(arena.get(fresh).is_some());
    }

    #[test]
    fn stale_root_does_not_keep_a_reused_slot_alive() {
        let mut arena = Arena::new(4);
        let old = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 1);
        let _fresh = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect([old]), 1);
        assert_eq!(arena.len(), 0);
    }

    #[test]
    fn stale_edge_does_not_keep_a_reused_slot_alive() {
        let mut arena = Arena::new(4);
        let holder = arena.alloc(node(vec![])).unwrap();
        let old = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect([holder]), 1);
        // The edge is stale: `old` was freed by the collection above.
        arena.get_mut(holder).unwrap().edges.push(old);
        let fresh = arena.alloc(node(vec![])).unwrap();
        assert_eq!(fresh.index, old.index);
        assert_eq!(arena.collect([holder]), 1);
        assert!(arena.get(holder).is_some());
        assert!(arena.get(fresh).is_none());
    }

    #[test]
    fn cross_arena_keys_are_refused() {
        let mut first = Arena::new(2);
        let mut second = Arena::new(2);
        let k1 = first.alloc(node(vec![])).unwrap();
        let k2 = second.alloc(node(vec![])).unwrap();
        // Both keys name slot 0 of generation 0, so only the arena identity
        // tells them apart.
        assert_eq!(k1.index, k2.index);
        assert_ne!(k1, k2);
        assert!(second.get(k1).is_none());
        assert!(second.get_mut(k1).is_none());
        assert_eq!(second.collect([k1]), 1);
        assert_eq!(second.len(), 0);
        assert!(first.get(k1).is_some());
    }

    #[test]
    fn unreachable_cycle_is_reclaimed() {
        let mut arena = Arena::new(4);
        let a = arena.alloc(node(vec![])).unwrap();
        let b = arena.alloc(node(vec![a])).unwrap();
        arena.get_mut(a).unwrap().edges.push(b);
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 2);
        assert_eq!(arena.len(), 0);
        assert!(arena.get(a).is_none());
        assert!(arena.get(b).is_none());
    }

    #[test]
    fn reachable_cycle_survives_and_unrelated_object_is_reclaimed() {
        let mut arena = Arena::new(4);
        let a = arena.alloc(node(vec![])).unwrap();
        let b = arena.alloc(node(vec![a])).unwrap();
        arena.get_mut(a).unwrap().edges.push(b);
        let c = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect([a]), 1);
        assert!(arena.get(a).is_some());
        assert!(arena.get(b).is_some());
        assert!(arena.get(c).is_none());
    }

    #[test]
    fn self_loop_is_kept_when_rooted_and_reclaimed_otherwise() {
        let mut arena = Arena::new(2);
        let s = arena.alloc(node(vec![])).unwrap();
        arena.get_mut(s).unwrap().edges.push(s);
        assert_eq!(arena.collect([s]), 0);
        assert!(arena.get(s).is_some());
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 1);
        assert!(arena.get(s).is_none());
    }

    #[test]
    fn deep_reachable_chain_survives_and_deep_unreachable_chain_is_reclaimed() {
        let mut arena = Arena::new(CHAIN);
        let keys = chain(&mut arena, CHAIN);
        assert_eq!(arena.collect([keys[0]]), 0);
        assert_eq!(arena.len(), CHAIN);
        assert!(arena.get(keys[CHAIN - 1]).is_some());
        assert_eq!(arena.collect(std::iter::empty::<Key>()), CHAIN);
        assert_eq!(arena.len(), 0);
    }

    #[test]
    fn duplicate_roots_are_counted_once() {
        let mut arena = Arena::new(4);
        let a = arena.alloc(node(vec![])).unwrap();
        let _b = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect([a, a, a]), 1);
        assert_eq!(arena.len(), 1);
    }

    #[test]
    fn sweep_clears_marks_for_the_next_collection() {
        let mut arena = Arena::new(4);
        let b = arena.alloc(node(vec![])).unwrap();
        let a = arena.alloc(node(vec![b])).unwrap();
        assert_eq!(arena.collect([a]), 0);
        // If the survivors kept their marks, `b` would stay alive here.
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 2);
    }

    #[test]
    fn unwinding_trace_leaves_no_stale_marks() {
        let mut arena = Arena::new(8);
        let y = arena.alloc(node(vec![])).unwrap();
        let x = arena.alloc(node(vec![y])).unwrap();
        let r = arena.alloc(node(vec![x])).unwrap();
        let u = arena.alloc(node(vec![])).unwrap();
        arena.get(x).unwrap().fail_once.set(true);

        let unwound = catch_unwind(AssertUnwindSafe(|| arena.collect([r])));
        assert!(unwound.is_err());

        // `x` was marked before its trace panicked. Without the clear at the
        // start of marking, `y` would be wrongly reclaimed here.
        assert_eq!(arena.collect([r]), 1);
        assert!(arena.get(r).is_some());
        assert!(arena.get(x).is_some());
        assert!(arena.get(y).is_some());
        assert!(arena.get(u).is_none());
    }

    #[test]
    fn slot_with_exhausted_generation_is_retired() {
        let mut arena = Arena::new(4);
        let first = arena.alloc(node(vec![])).unwrap();
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 1);
        // Set the vacant slot to the last generation before it is reused.
        arena.slots[first.index].generation = u64::MAX;
        let last = arena.alloc(node(vec![])).unwrap();
        assert_eq!(last.index, first.index);
        assert_eq!(last.generation, u64::MAX);
        assert_eq!(arena.collect(std::iter::empty::<Key>()), 1);
        assert!(arena.free.is_empty());
        let next = arena.alloc(node(vec![])).unwrap();
        assert_ne!(next.index, first.index);
        assert!(arena.get(last).is_none());
        assert!(arena.get(next).is_some());
    }
}
