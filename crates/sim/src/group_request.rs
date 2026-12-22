//! Запрос пути на группу: один поиск на всех, потом раздача путей.
//!
//! Групповой приказ ставит в очередь путей (`path_queue.rs`) один такой
//! запрос. Работа по нему идёт в два этапа, оба ограничены на тик:
//! 1. Поиск `GroupSearch` от клетки точки запроса до клеток всех юнитов.
//!    Предел общий с личными поисками, в клетках.
//! 2. Раздача: каждый юнит получает точки пути до своего места в строю
//!    (`points_to_place`). Предел в юнитах: путь надо сгладить, и сотни
//!    длинных путей в одном тике растянули бы его на несколько
//!    миллисекунд. Юнит, получивший путь, уходит из списка запроса
//!    и едет, остальные ждут следующего тика.
//!
//! Юниту может не достаться группового пути: он стоит в стене или вне
//! карты, отрезан от точки запроса, или его место не видно из зоны
//! строя. Такой юнит получает личный запрос.
//!
//! Хеш. В нём список клеток, с которым создан поиск. Восстановить его
//! по миру нельзя: пока поиск идёт, юнитов могут сдвинуть соседи
//! или увести новый приказ. Рабочие списки самого поиска не пишутся: они
//! следуют из карты, цели, списка клеток и числа раскрытых.

use crate::group_search::{GroupSearch, GroupStep};
use crate::hash::StateHasher;
use crate::map::{CellCoord, Map};
use crate::path_queue::PathRequest;
use crate::place_path::{points_to_place, zone_radius};
use crate::unit::UnitId;
use crate::unit_path::connect_ends;
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;

/// Юнит группы и его место в строю.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GroupMember {
    pub unit: UnitId,
    pub place: Vec2Fixed,
}

/// Запрос пути на группу.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GroupRequest {
    /// Точка, от клетки которой идёт поиск. Должна лежать на карте.
    pub target: Vec2Fixed,
    /// Кому путь ещё не выдан, в порядке раздачи.
    pub members: Vec<GroupMember>,
}

/// Начатая работа по групповому запросу.
pub struct GroupWork {
    search: GroupSearch,
    /// Клетки юнитов, с которыми создан поиск. Нужны только хешу.
    unit_cells: Vec<CellCoord>,
    /// Радиус зоны строя. Считается в начале: при раздаче юниты уходят
    /// из запроса, и по оставшимся местам зона вышла бы меньше.
    zone_radius: u32,
    /// Поиск окончен, идёт раздача путей.
    handing_out: bool,
}

impl GroupRequest {
    /// Записывает запрос в хеш мира.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        // Разбор на поля целиком: новое поле без строки в хеше
        // не скомпилируется.
        let GroupRequest { target, members } = self;
        let Vec2Fixed { x, y } = *target;
        hasher.write_i64(x.raw());
        hasher.write_i64(y.raw());

        write_count(hasher, members.len());
        for member in members {
            let GroupMember { unit, place } = *member;
            let UnitId { index, generation } = unit;
            let Vec2Fixed { x, y } = place;
            hasher.write_u32(index);
            hasher.write_u32(generation);
            hasher.write_i64(x.raw());
            hasher.write_i64(y.raw());
        }
    }
}

impl GroupWork {
    /// Начинает работу. Точка запроса вне карты это паника: такой приказ
    /// `move_group` раздаёт личными запросами.
    pub fn new(map: &Map, units: &UnitStore, group: &GroupRequest) -> GroupWork {
        let target_cell = match map.cell_at(group.target) {
            Some(cell) => cell,
            None => panic!("GroupWork: the target of the group is outside the map"),
        };

        let mut unit_cells = Vec::new();
        let mut places = Vec::new();
        for member in &group.members {
            places.push(member.place);
            // Погибший юнит и юнит вне карты в поиске не участвуют.
            if let Some(unit) = units.get(member.unit)
                && let Some(cell) = map.cell_at(unit.position)
            {
                unit_cells.push(cell);
            }
        }

        GroupWork {
            search: GroupSearch::new(map, target_cell, &unit_cells),
            unit_cells,
            zone_radius: zone_radius(map, target_cell, &places),
            handing_out: false,
        }
    }

    /// Сколько клеток раскрыл поиск.
    pub fn expanded(&self) -> u32 {
        self.search.expanded()
    }

    /// Поиск окончен, идёт раздача путей.
    pub fn is_handing_out(&self) -> bool {
        self.handing_out
    }

    /// Ведёт поиск и вычитает раскрытые клетки из `cells_left`.
    /// `true`: поиск окончен, можно раздавать пути.
    pub fn advance(&mut self, map: &Map, cells_left: &mut u32) -> bool {
        if self.handing_out {
            // Поиск окончен в одном из прошлых тиков.
            return true;
        }
        let expanded_before = self.search.expanded();
        let step = self.search.advance(map, *cells_left);
        *cells_left -= self.search.expanded() - expanded_before;
        match step {
            GroupStep::Finished => {
                self.handing_out = true;
                true
            }
            GroupStep::NotFinished => false,
        }
    }

    /// Раздаёт пути первым юнитам запроса, не больше `paths_left`,
    /// и убирает их из `group.members`. Ответ: личные запросы для тех,
    /// кому групповой путь не достался.
    ///
    /// В предел считается каждый юнит, до которого дошла очередь, даже
    /// если пути он не получил: правило проще, а ошибка только в сторону
    /// меньшей работы.
    pub fn hand_out(
        &self,
        map: &Map,
        units: &mut UnitStore,
        group: &mut GroupRequest,
        paths_left: &mut u32,
    ) -> Vec<PathRequest> {
        let mut left_without_path = Vec::new();
        let count = group.members.len().min(*paths_left as usize);
        // `drain` вынимает первых `count` юнитов из списка.
        for member in group.members.drain(..count) {
            *paths_left -= 1;
            let unit = match units.get_mut(member.unit) {
                Some(unit) => unit,
                // Юнит погиб, пока группа ждала.
                None => continue,
            };
            match self.path_to_place(map, unit.position, member.place) {
                Some(path) => unit.path = connect_ends(map, unit.position, path),
                None => left_without_path.push(PathRequest {
                    unit: member.unit,
                    target: member.place,
                    after: Vec::new(),
                }),
            }
        }
        left_without_path
    }

    /// Путь по записям группового поиска от точки `from`, где юнит стоит
    /// сейчас, до его места. `None`: нужен личный поиск (случаи в начале
    /// файла).
    fn path_to_place(
        &self,
        map: &Map,
        from: Vec2Fixed,
        place: Vec2Fixed,
    ) -> Option<Vec<Vec2Fixed>> {
        let from_cell = map.cell_at(from)?;
        let cells = self.search.path_from(map, from_cell)?;
        points_to_place(map, &cells, self.zone_radius, place)
    }

    /// Записывает начатую работу в хеш мира.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        let GroupWork {
            search,
            unit_cells,
            zone_radius,
            handing_out,
        } = self;

        let CellCoord { x, y } = search.target();
        hasher.write_u32(x);
        hasher.write_u32(y);
        hasher.write_u32(search.expanded());
        write_count(hasher, unit_cells.len());
        for cell in unit_cells {
            let CellCoord { x, y } = *cell;
            hasher.write_u32(x);
            hasher.write_u32(y);
        }
        hasher.write_u32(*zone_radius);
        hasher.write_bool(*handing_out);
    }
}

/// Записывает в хеш длину списка. Она идёт перед списком: иначе его
/// конец нельзя было бы отличить от того, что записано следом.
fn write_count(hasher: &mut StateHasher, count: usize) {
    match u64::try_from(count) {
        Ok(count) => hasher.write_u64(count),
        Err(_) => panic!("GroupRequest: list length does not fit in u64"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, apply_commands};
    use crate::invariants::check_invariants;
    use crate::path_queue::{Waiting, process_with_limits};
    use crate::path_smoothing::has_line_of_sight;
    use crate::test_maps::map_from;
    use crate::unit_path::path_for_unit;
    use crate::world::World;

    /// Предел, до которого тест заведомо не дойдёт.
    const NO_LIMIT: u32 = u32::MAX;

    /// Точка мира из двух целых.
    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Мир с юнитами в заданных точках.
    fn world_with_units(map: Map, positions: &[Vec2Fixed]) -> (World, Vec<UnitId>) {
        let mut world = World::new(0, map);
        let mut ids = Vec::new();
        for position in positions {
            ids.push(world.units.spawn(*position));
        }
        (world, ids)
    }

    /// Пять юнитов в столбик у левого края пустой карты 32 на 32.
    fn five_units() -> (World, Vec<UnitId>) {
        let column = [
            point(3, 3),
            point(3, 6),
            point(3, 9),
            point(3, 12),
            point(3, 15),
        ];
        world_with_units(Map::new(32, 32), &column)
    }

    /// Групповой приказ и его применение без шага мира.
    fn order_group(world: &mut World, units: &[UnitId], target: Vec2Fixed) {
        world.schedule_command(
            world.tick,
            Command::MoveGroup {
                units: units.to_vec(),
                target,
            },
        );
        apply_commands(world);
    }

    /// Личный приказ и его применение без шага мира.
    fn order_unit(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
        apply_commands(world);
    }

    /// Групповой запрос, стоящий в очереди под номером `index`.
    fn group_at(world: &World, index: usize) -> GroupRequest {
        match &world.path_queue.requests()[index] {
            // `clone` нужен по смыслу: тест держит снимок запроса.
            Waiting::Group(group) => group.clone(),
            Waiting::Unit(request) => panic!("ждали группу, стоит {request:?}"),
        }
    }

    fn path_of(world: &World, unit: UnitId) -> Vec<Vec2Fixed> {
        // `clone` нужен по смыслу: тест сравнивает снимок пути.
        world.units.get(unit).expect("юнит жив").path.clone()
    }

    /// Пути всех юнитов по порядку.
    fn paths_of(world: &World, units: &[UnitId]) -> Vec<Vec<Vec2Fixed>> {
        units.iter().map(|unit| path_of(world, *unit)).collect()
    }

    /// Ставит группу с заданными местами в обход `move_group`: так тест
    /// сам выбирает место, которое не видно.
    fn add_group(world: &mut World, target: Vec2Fixed, members: &[(UnitId, Vec2Fixed)]) {
        let mut list = Vec::new();
        for (unit, place) in members {
            list.push(GroupMember {
                unit: *unit,
                place: *place,
            });
        }
        world.path_queue.add_group(GroupRequest {
            target,
            members: list,
        });
    }

    #[test]
    fn group_order_is_one_request_and_the_units_wait() {
        let (mut world, ids) = five_units();
        order_group(&mut world, &ids, point(50, 50));

        assert_eq!(world.path_queue.len(), 1);
        let group = group_at(&world, 0);
        assert_eq!(group.target, point(50, 50));
        assert_eq!(world.path_queue.waiting_units(), ids);
        assert_eq!(paths_of(&world, &ids), vec![Vec::new(); 5]);
        check_invariants(&world);
    }

    #[test]
    fn with_enough_budget_every_unit_goes_straight_to_its_place() {
        let (mut world, ids) = five_units();
        order_group(&mut world, &ids, point(50, 50));
        let group = group_at(&world, 0);
        process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);

        assert!(world.path_queue.is_empty());
        for member in &group.members {
            assert_eq!(path_of(&world, member.unit), vec![member.place]);
        }
    }

    /// Стена поперёк карты 12 на 10 с проходом у правого края.
    fn map_with_a_gap() -> Map {
        map_from(&[
            "............",
            "............",
            "............",
            "............",
            "############",
            "..........##",
            "............",
            "............",
            "............",
            "............",
        ])
    }

    #[test]
    fn unreachable_side_and_gap_in_the_wall() {
        // Сплошная стена: группа отрезана от цели. Личные запросы пути
        // тоже не находят, юниты стоят, очередь пуста.
        let (mut world, ids) = world_with_units(map_with_a_gap(), &[point(3, 3), point(6, 3)]);
        order_group(&mut world, &ids, point(11, 15));
        process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);
        assert!(world.path_queue.is_empty());
        assert_eq!(paths_of(&world, &ids), vec![Vec::new(); 2]);

        // Та же стена с проходом в клетке (9, 5): каждый отрезок пути
        // проходит по прямой видимости, последняя точка это место.
        let mut map = map_with_a_gap();
        map.set_passable(CellCoord { x: 9, y: 5 }, true);
        let (mut world, ids) = world_with_units(map, &[point(3, 3), point(6, 3)]);
        order_group(&mut world, &ids, point(5, 15));
        let group = group_at(&world, 0);
        process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);

        for member in &group.members {
            let unit = world.units.get(member.unit).expect("юнит жив");
            assert_eq!(unit.path.last(), Some(&member.place));
            assert!(unit.path.len() >= 2, "путь в обход: {:?}", unit.path);
            let mut from = world.map.cell_at(unit.position).expect("на карте");
            for next in &unit.path {
                let to = world.map.cell_at(*next).expect("на карте");
                assert!(has_line_of_sight(&world.map, from, to));
                from = to;
            }
        }
    }

    #[test]
    fn small_cell_budget_gives_the_same_paths_later() {
        let (mut at_once, ids) = five_units();
        order_group(&mut at_once, &ids, point(50, 50));
        process_with_limits(&mut at_once, NO_LIMIT, NO_LIMIT);

        let (mut slowly, ids) = five_units();
        order_group(&mut slowly, &ids, point(50, 50));
        let mut ticks = 0;
        while !slowly.path_queue.is_empty() {
            let before = slowly.path_queue.active_search_expanded().unwrap_or(0);
            process_with_limits(&mut slowly, 7, NO_LIMIT);
            if let Some(expanded) = slowly.path_queue.active_search_expanded() {
                assert_eq!(expanded, before + 7);
            }
            ticks += 1;
            assert!(ticks < 1000, "поиск не кончается");
        }

        assert!(ticks > 1);
        assert_eq!(paths_of(&slowly, &ids), paths_of(&at_once, &ids));
    }

    #[test]
    fn paths_are_handed_out_by_unit_number_within_the_limit() {
        let (mut world, ids) = five_units();
        order_group(&mut world, &ids, point(50, 50));

        for served in [2, 4] {
            process_with_limits(&mut world, NO_LIMIT, 2);
            assert!(world.path_queue.is_handing_out());
            assert_eq!(world.path_queue.waiting_units(), ids[served..].to_vec());
            for id in &ids[..served] {
                assert!(!path_of(&world, *id).is_empty());
            }
            check_invariants(&world);
        }
        process_with_limits(&mut world, NO_LIMIT, 2);
        assert!(world.path_queue.is_empty());
        assert!(!path_of(&world, ids[4]).is_empty());
    }

    #[test]
    fn two_groups_share_the_limit_of_paths() {
        let (mut world, ids) = five_units();
        order_group(&mut world, &ids[..2], point(50, 50));
        order_group(&mut world, &ids[2..], point(50, 10));

        // Двое из первой группы и один из второй.
        process_with_limits(&mut world, NO_LIMIT, 3);
        assert_eq!(world.path_queue.len(), 1);
        assert_eq!(world.path_queue.waiting_units(), ids[3..].to_vec());
    }

    #[test]
    fn unit_with_a_new_order_leaves_the_group_at_any_stage() {
        // (клеток, путей) до нового приказа: группа ждёт, ищет, раздаёт.
        for (cells, paths) in [(0, 0), (7, 0), (NO_LIMIT, 1)] {
            let (mut world, ids) = five_units();
            order_group(&mut world, &ids, point(50, 50));
            process_with_limits(&mut world, cells, paths);

            order_unit(&mut world, ids[3], point(3, 40));
            assert_eq!(world.path_queue.len(), 2);
            check_invariants(&world);

            process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);
            assert!(world.path_queue.is_empty());
            assert_eq!(path_of(&world, ids[3]), vec![point(3, 40)]);
            for index in [0, 1, 2, 4] {
                assert!(!path_of(&world, ids[index]).is_empty());
            }
        }
    }

    #[test]
    fn group_whose_units_all_left_is_dropped_with_its_search() {
        let (mut world, ids) = five_units();
        order_group(&mut world, &ids, point(50, 50));
        process_with_limits(&mut world, 7, 0);
        assert_eq!(world.path_queue.active_search_expanded(), Some(7));

        order_group(&mut world, &ids, point(50, 10));

        assert_eq!(world.path_queue.len(), 1);
        assert_eq!(group_at(&world, 0).target, point(50, 10));
        assert_eq!(world.path_queue.active_search_expanded(), None);
    }

    #[test]
    fn dead_unit_is_skipped() {
        // Погиб до начала поиска и во время поиска.
        for cells in [0, 7] {
            let (mut world, ids) = five_units();
            order_group(&mut world, &ids, point(50, 50));
            if cells > 0 {
                process_with_limits(&mut world, cells, 0);
            }
            world.units.mark_for_removal(ids[1]);
            world.units.remove_marked();

            process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);
            assert!(world.path_queue.is_empty());
            for index in [0, 2, 3, 4] {
                assert!(!path_of(&world, ids[index]).is_empty());
            }
        }
    }

    #[test]
    fn units_in_a_wall_and_outside_the_map_get_their_own_requests() {
        let mut map = Map::new(16, 16);
        // Клетка (2, 2) это x и y от 4 до 6.
        map.set_passable(CellCoord { x: 2, y: 2 }, false);
        let positions = [point(5, 5), point(-3, 1), point(9, 9)];
        let (mut world, ids) = world_with_units(map, &positions);
        order_group(&mut world, &ids, point(25, 25));
        let group = group_at(&world, 0);

        // Группе хватает предела путей ровно на троих, а личным поискам
        // клеток не остаётся: видно, кто встал в очередь.
        let mut cells = 1;
        while matches!(world.path_queue.requests()[0], Waiting::Group(_)) {
            process_with_limits(&mut world, cells, NO_LIMIT);
            cells = 1;
        }
        // Юнит вне карты поиска не требует, но стоит в очереди за первым.
        assert_eq!(world.path_queue.waiting_units(), ids[..2].to_vec());
        assert_eq!(path_of(&world, ids[2]), vec![group.members[2].place]);

        process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);
        for index in 0..3 {
            let expected = path_for_unit(&world.map, positions[index], group.members[index].place);
            assert_eq!(Some(path_of(&world, ids[index])), expected);
        }
    }

    #[test]
    fn unit_whose_place_is_hidden_finds_its_own_path() {
        // Место в клетке (3, 0) за стеной от цели (1, 0). Проход далеко
        // наверху, из зоны строя (три клетки) его не видно.
        let map = map_from(&[
            ".....", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..",
        ]);
        let place = point(7, 1);
        let (mut world, ids) = world_with_units(map, &[point(1, 1)]);
        add_group(&mut world, point(3, 1), &[(ids[0], place)]);
        process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);

        assert!(world.path_queue.is_empty());
        let expected = path_for_unit(&world.map, point(1, 1), place);
        assert!(expected.is_some());
        assert_eq!(Some(path_of(&world, ids[0])), expected);
    }

    #[test]
    fn place_seen_only_from_the_zone_needs_no_own_request() {
        // Из клетки цели (4, 0) место в клетке (2, 2) закрыто стеной,
        // а с дороги к цели, внутри зоны строя, видно.
        let map = map_from(&[".....", ".....", "...##", "....."]);
        let place = point(5, 5);
        let (mut world, ids) = world_with_units(map, &[point(1, 1)]);
        add_group(&mut world, point(9, 1), &[(ids[0], place)]);
        // По клетке за раз: личный поиск, если бы он понадобился,
        // не успел бы кончиться вместе с групповым.
        while path_of(&world, ids[0]).is_empty() {
            assert_eq!(world.path_queue.len(), 1);
            assert!(matches!(world.path_queue.requests()[0], Waiting::Group(_)));
            process_with_limits(&mut world, 1, NO_LIMIT);
        }
        assert!(world.path_queue.is_empty());
        assert_eq!(path_of(&world, ids[0]), vec![place]);
    }

    #[test]
    fn unit_pushed_to_the_next_cell_during_the_search_gets_a_path() {
        let (mut world, ids) = five_units();
        order_group(&mut world, &ids, point(50, 50));
        let place = group_at(&world, 0).members[0].place;
        process_with_limits(&mut world, 7, 0);
        // Из клетки (1, 1) в клетку (2, 1), ближе к цели.
        world.units.get_mut(ids[0]).expect("юнит жив").position = point(5, 3);

        process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);
        assert_eq!(path_of(&world, ids[0]).last(), Some(&place));
    }

    #[test]
    #[should_panic(expected = "outside the map")]
    fn group_with_a_target_outside_the_map_panics() {
        let (mut world, ids) = five_units();
        add_group(&mut world, point(-5, 5), &[(ids[0], point(-5, 5))]);
        process_with_limits(&mut world, NO_LIMIT, NO_LIMIT);
    }

    #[test]
    fn hash_depends_on_every_part_of_the_request() {
        let hash_of = |target: Vec2Fixed, members: &[(usize, Vec2Fixed)]| {
            let (mut world, ids) = five_units();
            let mut list = Vec::new();
            for (index, place) in members {
                list.push((ids[*index], *place));
            }
            add_group(&mut world, target, &list);
            world.hash()
        };
        let base = hash_of(point(9, 9), &[(0, point(9, 9)), (1, point(12, 9))]);
        for other in [
            hash_of(point(9, 10), &[(0, point(9, 9)), (1, point(12, 9))]),
            hash_of(point(9, 9), &[(0, point(9, 9)), (2, point(12, 9))]),
            hash_of(point(9, 9), &[(0, point(9, 9)), (1, point(12, 8))]),
            hash_of(point(9, 9), &[(0, point(9, 9))]),
        ] {
            assert_ne!(base, other);
        }
    }

    #[test]
    fn hash_depends_on_the_progress_of_the_work() {
        let hash_after = |cells: u32, paths: u32| {
            let (mut world, ids) = five_units();
            order_group(&mut world, &ids, point(50, 50));
            process_with_limits(&mut world, cells, paths);
            world.hash()
        };
        let searched = hash_after(7, 0);
        assert_eq!(searched, hash_after(7, 0));
        assert_ne!(searched, hash_after(8, 0));
        // Раздача началась; раздача продвинулась.
        assert_ne!(hash_after(NO_LIMIT, 0), searched);
        assert_ne!(hash_after(NO_LIMIT, 0), hash_after(NO_LIMIT, 1));
    }

    #[test]
    fn hash_remembers_the_cells_the_search_started_with() {
        // Юниты стоят одинаково, но в первом мире один из них сдвинут
        // уже после начала поиска: дальше миры могут разойтись.
        let (mut moved, ids) = five_units();
        order_group(&mut moved, &ids, point(50, 50));
        process_with_limits(&mut moved, 7, 0);
        moved.units.get_mut(ids[4]).expect("юнит жив").position = point(5, 15);

        let (mut stood, ids) = five_units();
        order_group(&mut stood, &ids, point(50, 50));
        stood.units.get_mut(ids[4]).expect("юнит жив").position = point(5, 15);
        process_with_limits(&mut stood, 7, 0);

        assert_ne!(moved.hash(), stood.hash());
    }
}
