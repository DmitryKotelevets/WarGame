//! Расстановка группы: места вокруг точки приказа и кому какое.
//!
//! Групповой приказ (`Command::MoveGroup`) называет одну точку, а встать
//! в неё может только один юнит. Этот модуль превращает точку в список
//! мест и раздаёт их юнитам. Вызывает его `command.rs` в момент, когда
//! приказ применяется; дальше каждый юнит едет на своё место обычным
//! путём, как по приказу `MoveTo`.
//!
//! Места стоят на квадратной решётке с центром в точке приказа: блок.
//! Они перебираются кольцами от центра наружу, поэтому один юнит встаёт
//! ровно в точку, девять встают квадратом 3 на 3, а неполное кольцо
//! заполняется с ближних к центру мест. Место в непроходимой клетке
//! пропускается: вместо него берётся следующее. Место ближе радиуса
//! к стене отодвигается от неё: вплотную корпус не встанет. Место
//! за краем карты тоже пропускается, если сама точка приказа на карте.
//!
//! Раздача: места обходятся от самого дальнего от группы к ближнему,
//! и каждому достаётся ближайший ещё свободный юнит. Передние юниты
//! так уезжают на дальний край блока и не загораживают места задним.
//!
//! Обе функции ничего не хранят и мир не меняют: ответ зависит только
//! от аргументов. Случайности нет, все равенства решаются порядком
//! перебора и номером юнита.
//!
//! Раздача не окончательна: по дороге соседи меняются местами, если так
//! ближе (`place_swap.rs`).

use crate::fixed::Fixed;
use crate::map::Map;
use crate::unit::{UNIT_RADIUS, UnitId};
use crate::vec2::Vec2Fixed;
use crate::wall_push::{body_fits, push_out_of_walls};

/// Расстояние между соседними местами: два радиуса юнита (2) и зазор 1/2.
/// Пока радиус у всех один (`UNIT_RADIUS`); с разными радиусами шаг
/// придётся считать по группе.
///
/// Это функция, а не константа: `Fixed::from_ratio` нельзя вызвать при
/// объявлении `const`.
pub fn formation_spacing() -> Fixed {
    Fixed::from_ratio(5, 2)
}

/// Сколько лишних колец перебирается сверх тех, что вместили бы группу
/// на чистом поле, прежде чем поиск мест сдаётся. Нужен, чтобы перебор
/// кончался, когда точка приказа посреди сплошной стены.
const EXTRA_RINGS: i32 = 10;

/// `count` мест для группы вокруг точки `target`, от ближних к центру
/// к дальним.
///
/// Если проходимых мест не набралось (вокруг сплошная стена), остаток
/// списка заполняется самой точкой `target`: такие юниты поедут в неё,
/// как по приказу `MoveTo`.
pub fn formation_points(map: &Map, target: Vec2Fixed, count: usize) -> Vec<Vec2Fixed> {
    let spacing = formation_spacing();
    let target_is_on_the_map = map.cell_at(target).is_some();
    let mut places = Vec::new();

    // Кольцо номер `ring` это клетки решётки, у которых больший из двух
    // номеров (по x или по y, без знака) равен `ring`: рамка квадрата
    // со стороной `2 * ring + 1`. Кольцо 0 это сам центр.
    let last_ring = rings_for(count) + EXTRA_RINGS;
    for ring in 0..=last_ring {
        if places.len() >= count {
            break;
        }

        // Клетки рамки: строками снизу вверх, в строке слева направо.
        let mut ring_cells: Vec<(i32, i32)> = Vec::new();
        for row in -ring..=ring {
            for column in -ring..=ring {
                let on_the_frame = row.abs() == ring || column.abs() == ring;
                if on_the_frame {
                    ring_cells.push((column, row));
                }
            }
        }
        // Сначала ближние к центру: середины сторон, углы последними.
        // Неполное кольцо тогда растёт крестом, а не с одного угла.
        // Сортировка устойчивая: равноудалённые остаются в порядке
        // перебора выше.
        ring_cells.sort_by_key(|(column, row)| column * column + row * row);

        for (column, row) in ring_cells {
            if places.len() >= count {
                break;
            }
            let offset = Vec2Fixed::new(
                spacing * Fixed::from_int(column),
                spacing * Fixed::from_int(row),
            );
            // Место у стены отодвигается так, чтобы корпус поместился.
            // Сдвинутое может налезть на соседнее: тогда берётся
            // следующее.
            let place = push_out_of_walls(map, target + offset, UNIT_RADIUS);
            // За краем карты места не раздаются, пока сама точка приказа
            // на карте: там нет сетки, и толпа у края застревала бы.
            // Точка за картой это временный случай (`unit_path.rs`).
            if target_is_on_the_map && map.cell_at(place).is_none() {
                continue;
            }
            if body_fits(map, place, UNIT_RADIUS) && !is_taken(&places, place) {
                places.push(place);
            }
        }
    }

    // Мест не хватило: остальным достаётся сама точка приказа.
    while places.len() < count {
        places.push(target);
    }
    places
}

/// Сколько колец вокруг центра нужно, чтобы на чистом поле вместить
/// `count` мест: наименьшее `rings`, при котором квадрат со стороной
/// `2 * rings + 1` не меньше `count`.
fn rings_for(count: usize) -> i32 {
    let mut rings: i32 = 0;
    loop {
        let side = (2 * rings + 1) as usize;
        if side * side >= count {
            return rings;
        }
        rings += 1;
    }
}

/// Занято ли место: до одного из уже взятых меньше двух радиусов,
/// и два корпуса рядом не поместятся.
fn is_taken(places: &[Vec2Fixed], place: Vec2Fixed) -> bool {
    let two_bodies = UNIT_RADIUS + UNIT_RADIUS;
    places
        .iter()
        .any(|taken| (place - *taken).length() < two_bodies)
}

/// Раздаёт места юнитам. `units` это пары «юнит, где он стоит»
/// по порядку номеров; мест столько же, сколько юнитов. Ответ: место
/// для каждого юнита, в том же порядке, что `units`.
pub fn assign_places(units: &[(UnitId, Vec2Fixed)], places: &[Vec2Fixed]) -> Vec<Vec2Fixed> {
    if units.len() != places.len() {
        panic!(
            "assign_places: {} units but {} places",
            units.len(),
            places.len()
        );
    }
    if units.is_empty() {
        return Vec::new();
    }

    // Середина группы: среднее позиций. От неё меряется, какое место
    // дальнее, а какое ближнее.
    let mut sum = Vec2Fixed::ZERO;
    for (_, position) in units {
        sum = sum + *position;
    }
    let unit_count = match i32::try_from(units.len()) {
        Ok(count) => Fixed::from_int(count),
        Err(_) => panic!("assign_places: group size does not fit in i32"),
    };
    let centre = Vec2Fixed::new(sum.x / unit_count, sum.y / unit_count);

    // Номера мест от дальнего от середины группы к ближнему. Сравниваются
    // квадраты расстояний: порядок тот же, а корень не нужен. Сортировка
    // устойчивая: равноудалённые остаются в порядке списка мест.
    let mut place_order: Vec<usize> = (0..places.len()).collect();
    place_order.sort_by_key(|&number| {
        let distance = (places[number] - centre).length_squared();
        // `Reverse` переворачивает сравнение: большее идёт первым.
        std::cmp::Reverse(distance)
    });

    // Какое место кому досталось, по номеру юнита в списке `units`.
    let mut assigned: Vec<Option<Vec2Fixed>> = vec![None; units.len()];
    for place_number in place_order {
        let place = places[place_number];

        // Ближайший к месту юнит из тех, кто ещё без места. При равном
        // расстоянии остаётся первый по списку, то есть меньший номер.
        let mut nearest: Option<(usize, Fixed)> = None;
        for (number, (_, position)) in units.iter().enumerate() {
            if assigned[number].is_some() {
                continue;
            }
            let distance = (place - *position).length_squared();
            let is_nearer = match nearest {
                Some((_, nearest_distance)) => distance < nearest_distance,
                None => true,
            };
            if is_nearer {
                nearest = Some((number, distance));
            }
        }

        match nearest {
            Some((number, _)) => assigned[number] = Some(place),
            // Мест столько же, сколько юнитов: свободный юнит есть.
            None => panic!("assign_places: no unit left for a place"),
        }
    }

    let mut result = Vec::new();
    for place in assigned {
        match place {
            Some(place) => result.push(place),
            None => panic!("assign_places: a unit was left without a place"),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::CellCoord;
    use crate::world::World;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Точка с координатами в половинах единицы: `halves(5, -1)` это
    /// (2,5; -0,5). Шаг решётки 5/2 записывается так точно.
    fn halves(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 2), Fixed::from_ratio(y, 2))
    }

    fn id(index: u32) -> UnitId {
        UnitId {
            index,
            generation: 0,
        }
    }

    /// Пары «юнит, позиция» с номерами 0, 1, 2... по порядку списка.
    fn units_at(positions: &[Vec2Fixed]) -> Vec<(UnitId, Vec2Fixed)> {
        let mut units = Vec::new();
        for (index, position) in positions.iter().enumerate() {
            units.push((id(index as u32), *position));
        }
        units
    }

    /// Есть ли в списке одинаковые точки.
    fn has_repeats(points: &[Vec2Fixed]) -> bool {
        for (index, first) in points.iter().enumerate() {
            for second in &points[index + 1..] {
                if first == second {
                    return true;
                }
            }
        }
        false
    }

    /// Мир на ровной карте с юнитами решёткой `columns` на `rows`
    /// с шагом 3, левый нижний в точке `corner`.
    fn world_with_block(corner: Vec2Fixed, columns: i32, rows: i32) -> (World, Vec<UnitId>) {
        let mut world = World::new(0, Map::new(128, 128));
        let mut ids = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                let position = corner + point(column * 3, row * 3);
                ids.push(world.units.spawn(position));
            }
        }
        (world, ids)
    }

    /// Все приехали (путь пуст) и никто ни на кого не наложен.
    fn assert_all_arrived_without_overlaps(world: &World) {
        // Как в тестах `collision.rs`: 2 минус допуск на округление.
        let touching = Fixed::from_int(2) - Fixed::from_ratio(1, 100);
        let units: Vec<_> = world.units.iter().collect();
        for (index, unit) in units.iter().enumerate() {
            assert!(unit.path.is_empty(), "{:?} не доехал", unit.id);
            for other in &units[index + 1..] {
                let gap = (unit.position - other.position).length();
                assert!(
                    gap >= touching,
                    "{:?} и {:?} наложены: расстояние {gap:?}",
                    unit.id,
                    other.id
                );
            }
        }
    }

    #[test]
    fn places_stay_on_the_map_unless_the_target_is_off_it() {
        let map = Map::new(32, 32);
        // Угол карты: без проверки три четверти строя были бы за краем.
        let places = formation_points(&map, point(1, 1), 60);
        assert_eq!(places.len(), 60);
        assert!(!has_repeats(&places));
        for place in places {
            assert!(map.cell_at(place).is_some(), "{place:?} за картой");
        }

        // Точка приказа за картой: блок вокруг неё, как раньше.
        let places = formation_points(&map, point(-20, -20), 9);
        assert_eq!(places[0], point(-20, -20));
        assert!(!has_repeats(&places));
    }

    #[test]
    fn single_place_is_the_target_itself() {
        let map = Map::new(32, 32);
        assert_eq!(
            formation_points(&map, point(20, 20), 1),
            vec![point(20, 20)]
        );
        assert_eq!(formation_points(&map, point(20, 20), 0), vec![]);
    }

    #[test]
    fn nine_places_are_a_three_by_three_block_around_the_target() {
        let map = Map::new(32, 32);
        let places = formation_points(&map, point(20, 20), 9);

        assert_eq!(places.len(), 9);
        // Центр первым, дальше кольцо вокруг него.
        assert_eq!(places[0], point(20, 20));
        for column in [35, 40, 45] {
            for row in [35, 40, 45] {
                assert!(
                    places.contains(&halves(column, row)),
                    "нет места ({column}/2, {row}/2)"
                );
            }
        }
    }

    #[test]
    fn incomplete_ring_is_filled_from_the_places_nearest_to_the_centre() {
        let map = Map::new(32, 32);
        let places = formation_points(&map, point(20, 20), 5);

        // Центр и четыре соседа по сторонам; углы кольца дальше
        // и остались бы следующим.
        for place in &places[1..] {
            assert_eq!((*place - point(20, 20)).length(), formation_spacing());
        }
        assert!(!has_repeats(&places));
    }

    #[test]
    fn places_are_distinct_and_at_least_one_spacing_apart() {
        let map = Map::new(64, 64);
        let places = formation_points(&map, point(60, 60), 100);

        assert_eq!(places.len(), 100);
        for (index, first) in places.iter().enumerate() {
            for second in &places[index + 1..] {
                assert!((*first - *second).length() >= formation_spacing());
            }
        }
    }

    #[test]
    fn place_in_a_wall_is_skipped_and_the_next_one_is_taken() {
        // Клетка (11, 10) это x от 22 до 24, y от 20 до 22: в неё
        // попадает место справа от центра (22,5; 20).
        let mut map = Map::new(32, 32);
        map.set_passable(CellCoord { x: 11, y: 10 }, false);
        let places = formation_points(&map, point(20, 20), 9);

        assert_eq!(places.len(), 9);
        assert!(!places.contains(&halves(45, 40)));
        assert!(!has_repeats(&places));
        for place in &places {
            let cell = map.cell_at(*place).expect("место на карте");
            assert!(map.is_passable(cell));
        }
    }

    #[test]
    fn target_deep_inside_a_wall_gives_the_target_for_everyone() {
        // Вся карта непроходима: мест нет, сколько ни перебирай.
        let mut map = Map::new(64, 64);
        for x in 0..64 {
            for y in 0..64 {
                map.set_passable(CellCoord { x, y }, false);
            }
        }
        let places = formation_points(&map, point(60, 60), 3);
        assert_eq!(places, vec![point(60, 60); 3]);
    }

    #[test]
    fn every_unit_gets_exactly_one_place() {
        let map = Map::new(64, 64);
        let places = formation_points(&map, point(60, 60), 7);
        let units = units_at(&[
            point(10, 10),
            point(13, 10),
            point(16, 10),
            point(10, 13),
            point(13, 13),
            point(16, 13),
            point(10, 16),
        ]);

        let assigned = assign_places(&units, &places);

        assert_eq!(assigned.len(), 7);
        assert!(!has_repeats(&assigned));
        for place in &assigned {
            assert!(places.contains(place));
        }
    }

    #[test]
    fn front_unit_gets_the_far_edge_of_the_block() {
        // Группа слева от цели, в ряд по оси x. Три места в ряд.
        let units = units_at(&[point(10, 20), point(13, 20), point(16, 20)]);
        let places = [point(40, 20), halves(75, 40), halves(85, 40)];

        let assigned = assign_places(&units, &places);

        // Передний (ближний к цели) юнит едет на дальнее место,
        // задний на ближнее: никто никому не загораживает дорогу.
        assert_eq!(
            assigned,
            vec![halves(75, 40), point(40, 20), halves(85, 40)]
        );
    }

    #[test]
    fn assignment_follows_positions_and_not_unit_numbers() {
        let map = Map::new(64, 64);
        let places = formation_points(&map, point(60, 60), 4);
        let positions = [point(10, 11), point(14, 9), point(12, 15), point(9, 20)];
        let reversed = [positions[3], positions[2], positions[1], positions[0]];

        let forward = assign_places(&units_at(&positions), &places);
        let backward = assign_places(&units_at(&reversed), &places);

        // Юнит, стоящий в той же точке, получает то же место, под каким
        // бы номером он ни шёл.
        for number in 0..4 {
            assert_eq!(forward[number], backward[3 - number]);
        }
    }

    #[test]
    fn group_order_gives_every_unit_its_own_destination() {
        let (mut world, ids) = world_with_block(point(10, 10), 3, 1);
        let target = point(40, 40);
        world.schedule_command(
            world.tick,
            Command::MoveGroup {
                units: ids.clone(),
                target,
            },
        );

        world.step();

        let expected = formation_points(&world.map, target, 3);
        let mut destinations = Vec::new();
        for id in &ids {
            let unit = world.units.get(*id).expect("юнит никто не удалял");
            destinations.push(unit.destination().expect("юнит получил путь"));
        }
        assert!(!has_repeats(&destinations));
        for destination in &destinations {
            assert!(expected.contains(destination));
        }
    }

    #[test]
    fn group_order_skips_dead_units_and_repeats() {
        let (mut world, ids) = world_with_block(point(10, 10), 3, 1);
        world.units.mark_for_removal(ids[1]);
        world.units.remove_marked();
        let target = point(40, 40);
        world.schedule_command(
            world.tick,
            Command::MoveGroup {
                units: vec![ids[2], ids[1], ids[0], ids[2]],
                target,
            },
        );

        world.step();

        // Живых двое: заняты первые два места, третьего никто не получил.
        let expected = formation_points(&world.map, target, 2);
        let first = world.units.get(ids[0]).expect("юнит жив").destination();
        let third = world.units.get(ids[2]).expect("юнит жив").destination();
        assert_ne!(first, third);
        assert!(expected.contains(&first.expect("юнит получил путь")));
        assert!(expected.contains(&third.expect("юнит получил путь")));
    }

    #[test]
    fn group_of_one_moves_like_a_plain_move_order() {
        let (mut grouped, grouped_ids) = world_with_block(point(10, 10), 1, 1);
        let (mut plain, plain_ids) = world_with_block(point(10, 10), 1, 1);
        let target = point(33, 27);
        grouped.schedule_command(
            grouped.tick,
            Command::MoveGroup {
                units: grouped_ids.clone(),
                target,
            },
        );
        plain.schedule_command(
            plain.tick,
            Command::MoveTo {
                unit: plain_ids[0],
                target,
            },
        );

        for _ in 0..200 {
            grouped.step();
            plain.step();
            assert_eq!(
                grouped.units.get(grouped_ids[0]),
                plain.units.get(plain_ids[0])
            );
        }
        let arrived = grouped.units.get(grouped_ids[0]).expect("юнит жив");
        assert_eq!(arrived.position, target);
    }

    #[test]
    fn group_order_does_not_depend_on_the_order_of_the_list() {
        let (mut forward, forward_ids) = world_with_block(point(10, 10), 3, 2);
        let (mut backward, backward_ids) = world_with_block(point(10, 10), 3, 2);
        let mut reversed = backward_ids.clone();
        reversed.reverse();
        let target = point(40, 40);
        forward.schedule_command(
            forward.tick,
            Command::MoveGroup {
                units: forward_ids,
                target,
            },
        );
        backward.schedule_command(
            backward.tick,
            Command::MoveGroup {
                units: reversed,
                target,
            },
        );

        for _ in 0..50 {
            forward.step();
            backward.step();
        }

        // Очередь команд уже пуста, поэтому миры равны целиком.
        assert_eq!(forward.hash(), backward.hash());
    }

    #[test]
    fn twenty_units_arrive_and_stand_without_overlaps() {
        let (mut world, ids) = world_with_block(point(20, 20), 5, 4);
        world.schedule_command(
            world.tick,
            Command::MoveGroup {
                units: ids,
                target: point(80, 60),
            },
        );

        for _ in 0..600 {
            world.step();
        }

        assert_all_arrived_without_overlaps(&world);
    }

    #[test]
    fn hundred_units_arrive_and_stand_without_overlaps() {
        // Критерий вехи: 100 юнитов по одному приказу.
        let (mut world, ids) = world_with_block(point(20, 20), 10, 10);
        world.schedule_command(
            world.tick,
            Command::MoveGroup {
                units: ids,
                target: point(160, 120),
            },
        );

        // До цели около 150 единиц, это 600 тиков по прямой.
        for _ in 0..1500 {
            world.step();
        }

        assert_all_arrived_without_overlaps(&world);
    }

    #[test]
    fn hundred_units_give_the_same_hash_twice() {
        let mut hashes = Vec::new();
        for _ in 0..2 {
            let (mut world, ids) = world_with_block(point(20, 20), 10, 10);
            world.schedule_command(
                world.tick,
                Command::MoveGroup {
                    units: ids,
                    target: point(160, 120),
                },
            );
            for _ in 0..300 {
                world.step();
            }
            hashes.push(world.hash());
        }
        assert_eq!(hashes[0], hashes[1]);
    }

    #[test]
    fn twenty_vehicles_arrive_and_stand_without_overlaps() {
        let mut world = World::new(0, Map::new(128, 128));
        let mut ids = Vec::new();
        for row in 0..4 {
            for column in 0..5 {
                let position = point(20 + column * 3, 20 + row * 3);
                ids.push(
                    world
                        .units
                        .spawn_kind(position, crate::unit::UnitKind::Vehicle),
                );
            }
        }
        world.schedule_command(
            world.tick,
            Command::MoveGroup {
                units: ids,
                target: point(80, 60),
            },
        );

        for _ in 0..900 {
            world.step();
        }

        assert_all_arrived_without_overlaps(&world);
    }
}
