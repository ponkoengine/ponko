//! What order sprites at the same depth are drawn in: that of their entities,
//! wherever the world keeps them in memory, or by where they stand
//! (`Graphics::set_y_sort`).

use ponko_ecs::Entity;

use super::{DrawList, SpriteInstance, f16_value, sort_by_depth, z_key};

/// What a list knows about the entities behind its sprites.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct Entities {
    /// The depths sorted by y until they are turned off.
    kept_by_y: Vec<f32>,
    /// Those and the ones that the levels there now sort by y.
    by_y: Vec<f32>,
    /// Groups of sprites whose entities aren't in order in memory: the first
    /// sprite, and how many.
    groups: Vec<(u32, u32)>,
    /// The entity of each of their sprites, by its index, group after group.
    ids: Vec<u32>,
    /// The first sprite of the group being pushed, and where its `ids` start.
    open: Option<(usize, usize)>,
    /// The entities pushed since [`DrawList::start_tags`], with the first
    /// sprite of each.
    tags: Vec<(Entity, u32)>,
    /// Where sprites stand that aren't one sprite by itself: the first, how
    /// many, and the y.
    bases: Vec<(u32, u32, f32)>,

    // Scratch space.
    pairs: Vec<(u32, u32)>,
    places: Vec<u32>,
    ys: Vec<f32>,
}

impl Entities {
    #[doc(hidden)]
    pub fn clear(&mut self) {
        self.groups.clear();
        self.ids.clear();
        self.open = None;
        self.tags.clear();
        self.bases.clear();
        self.by_y.clone_from(&self.kept_by_y);
    }

    /// The last `n` entities told in the open group, if there is one.
    pub(super) fn last_of_group(&mut self, n: usize) -> Option<&mut [u32]> {
        let (_, first) = self.open?;
        let from = self.ids.len() - n;
        debug_assert!(first <= from, "the group was told every sprite's entity");
        Some(&mut self.ids[from..])
    }

    /// Forgets the last `n` entities told in the open group.
    pub(super) fn forget_last_of_group(&mut self, n: usize) {
        if self.open.is_some() {
            self.ids.truncate(self.ids.len() - n);
        }
    }

    /// Whether any depth is sorted by y.
    pub(super) fn any_by_y(&self) -> bool {
        !self.by_y.is_empty()
    }
}

/// Where a sprite stands: the lower edge of its picture, or its pivot if that
/// isn't in the middle.
#[doc(hidden)]
pub fn base_of(s: &SpriteInstance) -> f32 {
    let middle = f16_value(s.pivot[1]) == 0.5;
    s.pos[1] + if middle { s.size[1].abs() * 0.5 } else { 0.0 }
}

impl DrawList {
    /// Whether what is at depth `z` is drawn by where it stands, from now on.
    pub fn set_y_sort(&mut self, z: f32, on: bool) {
        for depths in [&mut self.entities.kept_by_y, &mut self.entities.by_y] {
            depths.retain(|other| *other != z);
            if on {
                depths.push(z);
            }
        }
    }

    /// Has what is at the depths `zs` drawn by where it stands, in this frame.
    pub fn sort_y_now(&mut self, zs: &[f32]) {
        let by_y = &mut self.entities.by_y;
        for z in zs {
            if !by_y.contains(z) {
                by_y.push(*z);
            }
        }
    }

    /// Whether depth `z` is sorted by y.
    #[inline]
    pub fn sorts_y(&self, z: f32) -> bool {
        self.entities.by_y.contains(&z)
    }

    /// Whether any depth is sorted by y.
    pub fn sorts_any_y(&self) -> bool {
        self.entities.any_by_y()
    }

    /// Begins a group: at the same depth, all that is pushed until
    /// [`end_group`](Self::end_group) is drawn in the order of its entities,
    /// which [`one_each`](Self::one_each) and [`end_tags`](Self::end_tags)
    /// tell.
    pub fn start_group(&mut self) {
        self.entities.open = Some((self.len(), self.entities.ids.len()));
    }

    /// The next sprites of the group are those of `entities`, one each.
    pub fn one_each(&mut self, entities: &[Entity]) {
        self.entities.ids.extend(entities.iter().map(|e| e.index()));
    }

    /// Ends the group. Costs one look at each sprite unless they are out of
    /// order in memory.
    pub fn end_group(&mut self) {
        let Some((first, ids)) = self.entities.open.take() else {
            return;
        };
        let n = self.len() - first;
        debug_assert_eq!(self.entities.ids.len() - ids, n, "every sprite has its entity");
        if self.entities.ids[ids..].is_sorted() {
            self.entities.ids.truncate(ids);
            return;
        }
        self.entities.groups.push((first as u32, n as u32));
        self.needs_sort = true;
    }

    /// Begins entities with any number of sprites each: part of the group if
    /// there is one, or else a group.
    pub fn start_tags(&mut self) {
        self.entities.tags.clear();
    }

    /// The sprites pushed from now on are those of `entity`.
    pub fn tag(&mut self, entity: Entity) {
        let first = self.len() as u32;
        self.entities.tags.push((entity, first));
    }

    /// Ends them: they are drawn in the order of the entities at the same
    /// depth, and by where `base` says each stands at depths sorted by y
    /// (`None`: its sprites say so themselves).
    pub fn end_tags(&mut self, base: impl Fn(Entity) -> Option<f32>) {
        let mut tags = std::mem::take(&mut self.entities.tags);
        let end = self.len() as u32;
        let ends = |i: usize| tags.get(i + 1).map_or(end, |next| next.1);
        if self.sorts_any_y() {
            for (i, &(e, first)) in tags.iter().enumerate() {
                let n = ends(i) - first;
                if n > 0
                    && self.sorts_y(self.zs[first as usize])
                    && let Some(y) = base(e)
                {
                    self.entities.bases.push((first, n, y));
                }
            }
        }
        let grouped = self.entities.open.is_some();
        if let Some(&(_, first)) = tags.first()
            && (grouped || !tags.is_sorted_by_key(|(e, _)| e.index()))
        {
            for (i, &(e, first)) in tags.iter().enumerate() {
                let n = (ends(i) - first) as usize;
                self.entities.ids.extend(std::iter::repeat_n(e.index(), n));
            }
            if !grouped {
                self.entities.groups.push((first, end - first));
                self.needs_sort = true;
            }
        }
        tags.clear();
        self.entities.tags = tags;
    }

    /// The `n` sprites from `first` on stand at `y`, if their depth is sorted
    /// by it.
    pub fn stand_at(&mut self, first: usize, n: usize, y: f32) {
        if n > 0 && self.sorts_y(self.zs[first]) {
            self.entities.bases.push((first as u32, n as u32, y));
        }
    }

    /// Fills `order` with every sprite and its depth's key, in the order they
    /// are drawn in, but for those at depths sorted by y.
    pub(super) fn order_by_depth(&mut self) {
        let entities = &mut self.entities;
        self.order.clear();
        if entities.groups.is_empty() {
            let keys = self.zs.iter().enumerate();
            self.order.extend(keys.map(|(i, &z)| (z_key(z), i as u32)));
            sort_by_depth(&mut self.order, &mut self.spare_order);
            return;
        }
        // First which sprite is where if the entities were in order.
        let places = &mut entities.places;
        places.clear();
        places.extend(0..self.zs.len() as u32);
        let mut ids = &entities.ids[..];
        for &(first, n) in &entities.groups {
            let (own, rest) = ids.split_at(n as usize);
            ids = rest;
            entities.pairs.clear();
            entities.pairs.extend(own.iter().copied().zip(first..));
            sort_by_depth(&mut entities.pairs, &mut self.spare_order);
            let group = &mut places[first as usize..(first + n) as usize];
            for (place, &(_, sprite)) in group.iter_mut().zip(&entities.pairs) {
                *place = sprite;
            }
        }
        let keys = places.iter().zip(0u32..);
        self.order
            .extend(keys.map(|(&sprite, at)| (z_key(self.zs[sprite as usize]), at)));
        sort_by_depth(&mut self.order, &mut self.spare_order);
        for (_, at) in &mut self.order {
            *at = places[*at as usize];
        }
    }

    /// Sorts what is at the depths sorted by y in `order`: who stands lower
    /// on the screen is drawn later.
    pub(super) fn order_by_y(&mut self) {
        let entities = &mut self.entities;
        if entities.by_y.is_empty() {
            return;
        }
        let ys = &mut entities.ys;
        ys.clear();
        if !entities.bases.is_empty() {
            ys.resize(self.zs.len(), f32::NAN);
            for &(first, n, y) in &entities.bases {
                ys[first as usize..(first + n) as usize].fill(y);
            }
        }
        for &z in &entities.by_y {
            let key = z_key(z);
            let from = self.order.partition_point(|&(k, _)| k < key);
            let to = from + self.order[from..].partition_point(|&(k, _)| k == key);
            let run = &mut self.order[from..to];
            let pairs = &mut entities.pairs;
            pairs.clear();
            pairs.extend(run.iter().zip(0u32..).map(|(&(_, sprite), at)| {
                let given = ys.get(sprite as usize).copied().filter(|y| !y.is_nan());
                (
                    z_key(given.unwrap_or_else(|| base_of(&self.instances[sprite as usize]))),
                    at,
                )
            }));
            sort_by_depth(pairs, &mut self.spare_order);
            entities.places.clear();
            entities.places.extend(run.iter().map(|&(_, sprite)| sprite));
            for (slot, &(_, at)) in run.iter_mut().zip(pairs.iter()) {
                slot.1 = entities.places[at as usize];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(tag: f32, y: f32, pivot: f32) -> SpriteInstance {
        SpriteInstance::new([tag, y], [10.0, 20.0], [0.5, pivot], 0.0, [255; 4])
    }

    fn drawn(list: &mut DrawList) -> Vec<f32> {
        list.finish().0.iter().map(|s| s.pos[0]).collect()
    }

    fn entities<const N: usize>(ids: [u32; N]) -> [Entity; N] {
        ids.map(|id| Entity::from_bits(u64::from(id)))
    }

    #[test]
    fn entities_out_of_order_in_memory_are_drawn_in_order_at_each_depth() {
        let mut list = DrawList::default();
        list.push(0, 5.0, sprite(100.0, 0.0, 0.5));
        list.start_group();
        let ids = [7, 2, 9, 4, 0];
        for (i, id) in ids.into_iter().enumerate() {
            list.push(0, (i % 2) as f32, sprite(id as f32, 0.0, 0.5));
        }
        list.one_each(&entities(ids));
        list.end_group();
        assert_eq!(drawn(&mut list), [0.0, 7.0, 9.0, 2.0, 4.0, 100.0]);
        // The same with many, over the counting sort.
        list.clear();
        list.start_group();
        let ids: Vec<u32> = (0..2000).map(|i| (i * 7) % 2000).collect();
        for &id in &ids {
            list.push(0, 1.0, sprite(id as f32, 0.0, 0.5));
        }
        let all: Vec<Entity> = ids.iter().map(|&id| Entity::from_bits(u64::from(id))).collect();
        list.one_each(&all);
        list.end_group();
        assert!(drawn(&mut list).is_sorted());
    }

    #[test]
    fn an_entity_with_several_sprites_keeps_them_together() {
        let mut list = DrawList::default();
        list.start_tags();
        for id in entities([3, 1]) {
            list.tag(id);
            for part in 0..3 {
                list.push(0, 0.0, sprite((id.index() * 10 + part) as f32, 0.0, 0.5));
            }
        }
        list.end_tags(|_| None);
        assert_eq!(drawn(&mut list), [10.0, 11.0, 12.0, 30.0, 31.0, 32.0]);
        // Also among others with one each, when they are one group.
        list.clear();
        list.start_group();
        list.push(0, 0.0, sprite(20.0, 0.0, 0.5));
        list.one_each(&entities([2]));
        list.start_tags();
        for id in entities([3, 1]) {
            list.tag(id);
            for part in 0..2 {
                list.push(0, 0.0, sprite((id.index() * 10 + part) as f32, 0.0, 0.5));
            }
        }
        list.end_tags(|_| None);
        list.end_group();
        assert_eq!(drawn(&mut list), [10.0, 11.0, 20.0, 30.0, 31.0]);
    }

    #[test]
    fn who_stands_lower_is_drawn_over_who_stands_higher() {
        let mut list = DrawList::default();
        list.set_y_sort(1.0, true);
        list.push(0, 2.0, sprite(9.0, 0.0, 0.5));
        list.push(0, 1.0, sprite(1.0, 50.0, 0.5)); // stands at 60
        list.push(1, 1.0, sprite(2.0, 55.0, 1.0)); // at 55, its feet
        list.push(0, 1.0, sprite(3.0, 0.0, 0.5)); // told to stand at 58
        list.stand_at(3, 1, 58.0);
        list.push(0, 0.0, sprite(4.0, 900.0, 0.5));
        assert_eq!(drawn(&mut list), [4.0, 2.0, 3.0, 1.0, 9.0]);
        let two = |list: &mut DrawList| {
            list.push(0, 1.0, sprite(1.0, 50.0, 0.5));
            list.push(0, 1.0, sprite(2.0, 0.0, 0.5));
            let drawn = drawn(list);
            list.clear();
            drawn
        };
        list.clear();
        list.set_y_sort(1.0, false);
        assert_eq!(two(&mut list), [1.0, 2.0]);
        // For one frame, as a level asks for it.
        list.sort_y_now(&[1.0, 1.0]);
        assert_eq!(two(&mut list), [2.0, 1.0]);
        assert_eq!(two(&mut list), [1.0, 2.0]);
    }
}
