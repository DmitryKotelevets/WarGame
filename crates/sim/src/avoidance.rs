//! Локальное избегание: едущий юнит объезжает соседа на пути.
//!
//! Путь из `pathfinding.rs` обходит стены, но про других юнитов не знает.
//! Без избегания встречные упираются лоб в лоб и стоят: расталкивание
//! (`collision.rs`) только не даёт им въехать друг в друга. Здесь юнит
//! заранее отворачивает в сторону.
//!
//! Способ простой, «руль»: юнит смотрит вперёд вдоль своего направления,
//! находит ближайшего соседа, который мешает проехать, и поворачивает
//! прочь от него на постоянный угол. Скоростей соседей, прогноза
//! и памяти о прошлом тике нет: решение каждый тик принимается заново
//! по позициям. Это грубее скоростных препятствий (RVO), зато весь расчёт
//! помещается в одну функцию и проверяется глазами.
//!
//! Правила:
//! - Попутный сосед не мешает: скорости у всех равны, и задний вечно
//!   обгонял бы переднего.
//! - Для остальных строится линия сближения: куда я еду, если считать
//!   соседа стоящим. Для стоящего и для встречного это просто моё
//!   направление. Для едущего наперерез линия наклонена ему навстречу:
//!   так помехой считается тот, с кем я правда встречусь, а не тот,
//!   кто успеет проехать.
//! - Мешает сосед, который на этой линии впереди, не дальше
//!   `look_ahead()` и ближе к ней, чем сумма радиусов плюс `margin()`.
//! - Сосед слева от линии: поворот вправо, и наоборот. Сосед ровно
//!   на линии: вправо. У встречной пары оба поворачивают каждый вправо
//!   и разъезжаются, как на дороге.
//!
//! Стен избегание не видит. Поворот, который ведёт в стену, отбрасывает
//! движение (`move_unit` в `movement.rs`): юнит едет прямо по пути.
//!
//! Для детерминизма: система только читает мир и отдаёт список
//! направлений; позиции меняет `move_units` отдельным проходом. Поэтому
//! каждый юнит видит соседей там, где они стояли в начале тика,
//! и результат не зависит от порядка обхода.

use crate::fixed::Fixed;
use crate::spatial_grid::SpatialGrid;
use crate::unit::Unit;
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;

// Три числа ниже стартовые, подобраны по тестам этого модуля. Это функции,
// а не константы: `Fixed::from_int` нельзя вызвать при объявлении `const`.

/// На сколько единиц мира вперёд юнит ищет помеху. Отсчитывается вдоль
/// направления движения, от центра юнита до центра соседа.
pub fn look_ahead() -> Fixed {
    Fixed::from_int(4)
}

/// Запас сбоку, сверх суммы радиусов: объезжать начинаем и того, мимо
/// кого прошли бы впритирку.
pub fn margin() -> Fixed {
    Fixed::from_ratio(1, 4)
}

/// Сила поворота: во сколько раз боковая составляющая нового направления
/// больше (или меньше) составляющей «вперёд». 1 это поворот на 45°.
pub fn steer_weight() -> Fixed {
    Fixed::ONE
}

/// Для каждой ячейки хранилища: направление длины 1, в котором юниту
/// надо ехать в этом тике, чтобы объехать помеху. `None`: объезжать
/// некого (или юнит стоит, или ячейка свободна), юнит едет прямо по пути.
///
/// `grid` должна быть построена из нынешних позиций юнитов.
pub fn steered_directions(units: &UnitStore, grid: &SpatialGrid) -> Vec<Option<Vec2Fixed>> {
    // Куда каждый юнит хочет ехать: направление длины 1 к первой точке
    // пути. У стоящих и у свободных ячеек ноль. Список нужен целиком
    // до первого решения: по нему юнит узнаёт, попутный ли сосед.
    let mut desired = vec![Vec2Fixed::ZERO; units.slot_count()];
    // Сосед может мешать с расстояния «мой радиус плюс его радиус».
    // Его радиус до запроса неизвестен, поэтому берётся наибольший
    // в мире, как в `collision.rs`.
    let mut max_radius = Fixed::ZERO;
    for unit in units.iter() {
        if unit.radius > max_radius {
            max_radius = unit.radius;
        }
        // Без гусеницы он никуда не едет, хотя путь у него есть. Ноль,
        // как у стоящего: иначе попутные не объезжали бы его, а толкали.
        if !unit.can_drive() {
            continue;
        }
        let target = match unit.path.first() {
            Some(target) => *target,
            None => continue,
        };
        match (target - unit.position).normalize() {
            Some(direction) => desired[slot_of(unit)] = direction,
            // Юнит стоит ровно в точке пути: в этом тике он её просто
            // снимет, ехать ему некуда.
            None => continue,
        }
    }

    let mut steered = vec![None; units.slot_count()];
    for unit in units.iter() {
        steered[slot_of(unit)] = steer(units, grid, &desired, max_radius, unit);
    }
    steered
}

/// Решение для одного юнита: куда отвернуть или `None`, если объезжать
/// некого.
fn steer(
    units: &UnitStore,
    grid: &SpatialGrid,
    desired: &[Vec2Fixed],
    max_radius: Fixed,
    unit: &Unit,
) -> Option<Vec2Fixed> {
    let direction = desired[slot_of(unit)];
    if direction == Vec2Fixed::ZERO {
        // Юнит стоит: отворачивать некому.
        return None;
    }

    // Самая дальняя помеха: `look_ahead()` вперёд и «сумма радиусов плюс
    // запас» вбок. Круг такого радиуса заведомо её накрывает (сумма двух
    // сторон треугольника больше третьей); лишних отсеют проверки ниже.
    let search_radius = look_ahead() + unit.radius + max_radius + margin();

    // Ближайшая помеха: расстояние до неё вдоль линии сближения и её
    // расстояние вбок от этой линии (со знаком).
    let mut nearest: Option<(Fixed, Fixed)> = None;

    // Соседи идут по порядку номеров. При равном расстоянии остаётся
    // тот, кто встретился первым, то есть меньший номер.
    for neighbour_id in grid.units_in_radius(unit.position, search_radius) {
        if neighbour_id == unit.id {
            continue;
        }
        let neighbour = match units.get(neighbour_id) {
            Some(neighbour) => neighbour,
            None => panic!(
                "steered_directions: grid holds {neighbour_id:?}, the store does not: \
                 the grid is stale"
            ),
        };

        // Попутный сосед: его направление близко к моему (косинус угла
        // больше 1/2, то есть угол меньше 60°). У стоящего направление
        // нулевое, произведение ноль: стоящий попутным не бывает.
        let neighbour_direction = desired[slot_of(neighbour)];
        if direction.dot(neighbour_direction) > Fixed::from_ratio(1, 2) {
            continue;
        }

        // Линия сближения. Смотрим на соседа так, будто он стоит,
        // а всё движение досталось мне: тогда я еду на него вдоль
        // разности наших направлений (скорости у всех равны). Для
        // стоящего соседа это моё направление, для встречного тоже,
        // а для едущего наперерез линия наклонена ему навстречу.
        let approach = match (direction - neighbour_direction).normalize() {
            Some(approach) => approach,
            // Направления равны: мы не сближаемся. Сюда не попасть,
            // попутных отсеяла проверка выше.
            None => continue,
        };

        let offset = neighbour.position - unit.position;

        // `dot` с направлением длины 1 это расстояние до соседа вдоль
        // линии сближения. Ноль и меньше: сосед сбоку или сзади,
        // мы расходимся.
        let ahead = approach.dot(offset);
        if ahead <= Fixed::ZERO || ahead > look_ahead() {
            continue;
        }

        // `perp_dot` с направлением длины 1 это расстояние от соседа
        // до линии сближения: плюс, если сосед слева, минус, если справа.
        // Оно же расстояние между центрами в момент, когда мы поравняемся.
        let sideways = approach.perp_dot(offset);
        if sideways.abs() >= unit.radius + neighbour.radius + margin() {
            continue;
        }

        let is_nearer = match nearest {
            Some((nearest_ahead, _)) => ahead < nearest_ahead,
            None => true,
        };
        if is_nearer {
            nearest = Some((ahead, sideways));
        }
    }

    let (_, sideways) = nearest?;

    // Направление, повёрнутое на 90° вправо (от оси Y к оси X).
    let right = Vec2Fixed::new(direction.y, -direction.x);
    // Помеха слева или ровно на линии: вправо. Помеха справа: влево.
    let side = if sideways >= Fixed::ZERO {
        right
    } else {
        -right
    };

    // Два перпендикулярных вектора длины 1 и `steer_weight()` в сумме
    // нулём быть не могут, поэтому направление у суммы есть всегда.
    match (direction + side.scale(steer_weight())).normalize() {
        Some(turned) => Some(turned),
        None => panic!("steered_directions: the turned direction has zero length"),
    }
}

/// Место юнита в списках «по значению на ячейку» по номеру его ячейки.
pub fn slot_of(unit: &Unit) -> usize {
    match usize::try_from(unit.id.index) {
        Ok(slot) => slot,
        // Возможно только на 16-битной платформе, игра на таких не идёт.
        Err(_) => panic!("avoidance: unit index does not fit in usize"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::{CellCoord, Map};
    use crate::unit::UnitId;
    use crate::world::World;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Точка с координатами в четвертях единицы: `quarters(5, -2)` это
    /// (1,25; -0,5). Четверть записывается в `Fixed` точно.
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    /// Хранилище по списку «где стоит, куда едет». `None` вместо цели:
    /// юнит стоит. Номера ячеек идут по порядку списка: 0, 1, 2...
    fn units_with_targets(list: &[(Vec2Fixed, Option<Vec2Fixed>)]) -> UnitStore {
        let mut units = UnitStore::new();
        for (position, target) in list {
            let id = units.spawn(*position);
            if let Some(target) = target {
                let unit = units.get_mut(id).expect("юнит только что создан");
                unit.drive_along(vec![*target]);
            }
        }
        units
    }

    /// Ответ `steered_directions` для такого списка юнитов.
    fn steered(list: &[(Vec2Fixed, Option<Vec2Fixed>)]) -> Vec<Option<Vec2Fixed>> {
        let units = units_with_targets(list);
        let grid = SpatialGrid::build(&Map::new(32, 32), &units);
        steered_directions(&units, &grid)
    }

    /// Направление юнита 0, который обязан отвернуть.
    fn turn_of_first(list: &[(Vec2Fixed, Option<Vec2Fixed>)]) -> Vec2Fixed {
        steered(list)[0].expect("юнит 0 должен отвернуть")
    }

    fn position(world: &World, id: UnitId) -> Vec2Fixed {
        world.units.get(id).expect("юнит никто не удалял").position
    }

    fn distance(world: &World, a: UnitId, b: UnitId) -> Fixed {
        (position(world, a) - position(world, b)).length()
    }

    fn has_arrived(world: &World, id: UnitId) -> bool {
        world
            .units
            .get(id)
            .expect("юнит никто не удалял")
            .path
            .is_empty()
    }

    /// Как в тестах `collision.rs`: 2 минус допуск на округление толчка.
    fn touching_distance() -> Fixed {
        Fixed::from_int(2) - Fixed::from_ratio(1, 100)
    }

    /// Приказывает юниту идти в точку; приказ сработает в ближайшем шаге.
    fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
    }

    // Во всех тестах функции юнит 0 стоит в (10, 10) и едет в +x.
    // Слева от него +y, справа −y.

    #[test]
    fn lone_unit_goes_straight() {
        let answer = steered(&[(point(10, 10), Some(point(30, 10)))]);
        assert_eq!(answer, vec![None]);
    }

    #[test]
    fn standing_unit_gets_no_direction() {
        // Стоящему отворачивать незачем, даже если на него едут.
        let answer = steered(&[(point(13, 10), None), (point(10, 10), Some(point(30, 10)))]);
        assert_eq!(answer[0], None);
    }

    #[test]
    fn neighbour_behind_is_ignored() {
        let answer = steered(&[
            (point(10, 10), Some(point(30, 10))),
            (point(8, 10), None),
            // Ровно сбоку: не впереди.
            (point(10, 12), None),
        ]);
        assert_eq!(answer[0], None);
    }

    #[test]
    fn neighbour_far_from_the_line_is_ignored() {
        // Сумма радиусов 2, запас 1/4: в трёх единицах от линии сосед
        // проезду не мешает.
        let answer = steered(&[(point(10, 10), Some(point(30, 10))), (point(13, 13), None)]);
        assert_eq!(answer[0], None);
    }

    #[test]
    fn neighbour_beyond_look_ahead_is_ignored() {
        let answer = steered(&[(point(10, 10), Some(point(30, 10))), (point(15, 10), None)]);
        assert_eq!(answer[0], None);
    }

    #[test]
    fn neighbour_ahead_on_the_left_turns_the_unit_right() {
        let turn = turn_of_first(&[(point(10, 10), Some(point(30, 10))), (point(13, 11), None)]);
        assert!(turn.x > Fixed::ZERO);
        assert!(turn.y < Fixed::ZERO);
    }

    #[test]
    fn neighbour_ahead_on_the_right_turns_the_unit_left() {
        let turn = turn_of_first(&[(point(10, 10), Some(point(30, 10))), (point(13, 9), None)]);
        assert!(turn.x > Fixed::ZERO);
        assert!(turn.y > Fixed::ZERO);
    }

    #[test]
    fn neighbour_exactly_on_the_line_turns_the_unit_right_by_45_degrees() {
        let turn = turn_of_first(&[(point(10, 10), Some(point(30, 10))), (point(13, 10), None)]);
        let expected = Vec2Fixed::from_ints(1, -1)
            .normalize()
            .expect("вектор не нулевой");
        assert_eq!(turn, expected);
    }

    #[test]
    fn turn_has_length_one() {
        let turn = turn_of_first(&[(point(10, 10), Some(point(27, 31))), (point(11, 12), None)]);
        let error = (turn.length() - Fixed::ONE).abs();
        assert!(error < Fixed::from_ratio(1, 1000));
    }

    #[test]
    fn neighbour_going_the_same_way_is_ignored() {
        let answer = steered(&[
            (point(10, 10), Some(point(30, 10))),
            (point(13, 10), Some(point(33, 10))),
        ]);
        assert_eq!(answer, vec![None, None]);
    }

    #[test]
    fn oncoming_units_both_turn_to_their_right() {
        let answer = steered(&[
            (point(10, 10), Some(point(30, 10))),
            (point(13, 10), Some(point(-10, 10))),
        ]);
        let first = answer[0].expect("юнит 0 должен отвернуть");
        let second = answer[1].expect("юнит 1 должен отвернуть");
        // Правая сторона у едущего в +x это −y, у едущего в −x это +y.
        assert!(first.y < Fixed::ZERO);
        assert!(second.y > Fixed::ZERO);
        // Повороты зеркальны: пара разъезжается симметрично.
        assert_eq!(first, -second);
    }

    #[test]
    fn nearest_of_two_blockers_decides_the_side() {
        // Ближний слева (поворот вправо), дальний справа (был бы влево).
        let near_first = turn_of_first(&[
            (point(10, 10), Some(point(30, 10))),
            (point(12, 11), None),
            (quarters(54, 36), None),
        ]);
        assert!(near_first.y < Fixed::ZERO);

        // Те же соседи в другом порядке номеров: ответ тот же.
        let far_first = turn_of_first(&[
            (point(10, 10), Some(point(30, 10))),
            (quarters(54, 36), None),
            (point(12, 11), None),
        ]);
        assert_eq!(far_first, near_first);
    }

    #[test]
    fn free_slot_gets_no_direction() {
        let mut units =
            units_with_targets(&[(point(10, 10), Some(point(30, 10))), (point(13, 10), None)]);
        let blocker = UnitId {
            index: 1,
            generation: 0,
        };
        units.mark_for_removal(blocker);
        units.remove_marked();
        let grid = SpatialGrid::build(&Map::new(32, 32), &units);

        // Помеха удалена: ячейка 1 свободна, юнит 0 едет прямо.
        assert_eq!(steered_directions(&units, &grid), vec![None, None]);
    }

    #[test]
    fn unit_drives_around_a_standing_unit() {
        let mut world = World::new(0, Map::new(64, 64));
        let stander = world.units.spawn(point(30, 20));
        let mover = world.units.spawn(point(20, 20));
        order_move(&mut world, mover, point(40, 20));

        for _ in 0..300 {
            world.step();
            assert!(distance(&world, stander, mover) >= touching_distance());
        }

        assert!(has_arrived(&world, mover));
        assert_eq!(position(&world, mover), point(40, 20));
        // Объезд обошёлся без толчков: стоящий не сдвинут ни на бит.
        assert_eq!(position(&world, stander), point(30, 20));
    }

    #[test]
    fn head_on_pair_passes_and_both_arrive() {
        let mut world = World::new(0, Map::new(64, 64));
        let left = world.units.spawn(point(20, 20));
        let right = world.units.spawn(point(40, 20));
        order_move(&mut world, left, point(40, 20));
        order_move(&mut world, right, point(20, 20));

        for _ in 0..300 {
            world.step();
            assert!(distance(&world, left, right) >= touching_distance());
        }

        assert!(has_arrived(&world, left));
        assert!(has_arrived(&world, right));
        assert_eq!(position(&world, left), point(40, 20));
        assert_eq!(position(&world, right), point(20, 20));
    }

    #[test]
    fn crossing_pair_passes_and_both_arrive() {
        // Пути пересекаются под прямым углом в (30, 30), оба подъезжают
        // к пересечению одновременно.
        let mut world = World::new(0, Map::new(64, 64));
        let eastbound = world.units.spawn(point(20, 30));
        let northbound = world.units.spawn(point(30, 20));
        order_move(&mut world, eastbound, point(40, 30));
        order_move(&mut world, northbound, point(30, 40));

        for _ in 0..300 {
            world.step();
            assert!(distance(&world, eastbound, northbound) >= touching_distance());
        }

        assert_eq!(position(&world, eastbound), point(40, 30));
        assert_eq!(position(&world, northbound), point(30, 40));
    }

    #[test]
    fn two_opposite_streams_pass_through_each_other() {
        // Критерий вехи. Два отряда по 10 (2 колонки на 5 рядов) стоят
        // друг против друга; каждый юнит едет на место своего визави.
        let mut world = World::new(0, Map::new(64, 64));
        let mut ids = Vec::new();
        for column in 0..2 {
            for row in 0..5 {
                let y = 40 + row * 3;
                let west = point(20 + column * 3, y);
                let east = point(60 + column * 3, y);
                let west_id = world.units.spawn(west);
                let east_id = world.units.spawn(east);
                order_move(&mut world, west_id, east);
                order_move(&mut world, east_id, west);
                ids.push((west_id, east));
                ids.push((east_id, west));
            }
        }

        // По прямой дорога занимает 160 тиков.
        for _ in 0..600 {
            world.step();
        }

        for (id, target) in ids {
            assert!(has_arrived(&world, id), "юнит {id:?} не доехал");
            assert_eq!(position(&world, id), target);
        }
    }

    #[test]
    fn result_does_not_depend_on_unit_order() {
        // Едущий, стоящий у него на пути и встречный. Во втором мире
        // те же юниты созданы в обратном порядке.
        let starts = [point(20, 20), quarters(120, 81), point(40, 23)];
        let targets = [Some(point(40, 20)), None, Some(point(20, 23))];

        let mut forward = World::new(0, Map::new(64, 64));
        let mut forward_ids = Vec::new();
        for number in 0..3 {
            let id = forward.units.spawn(starts[number]);
            if let Some(target) = targets[number] {
                order_move(&mut forward, id, target);
            }
            forward_ids.push(id);
        }

        let mut backward = World::new(0, Map::new(64, 64));
        let mut backward_ids = Vec::new();
        for number in (0..3).rev() {
            let id = backward.units.spawn(starts[number]);
            if let Some(target) = targets[number] {
                order_move(&mut backward, id, target);
            }
            backward_ids.push(id);
        }

        for _ in 0..150 {
            forward.step();
            backward.step();
            for number in 0..3 {
                assert_eq!(
                    position(&forward, forward_ids[number]),
                    position(&backward, backward_ids[2 - number])
                );
            }
        }
        // Проверка не пустая: едущий сошёл со своей прямой y = 20.
        assert!(has_arrived(&forward, forward_ids[0]));
    }

    #[test]
    fn turn_into_a_wall_is_replaced_by_the_straight_step() {
        // Нижний ряд клеток (y от 0 до 2) это стена. Юнит едет в +x
        // над ней, касаясь её корпусом, помеха стоит ровно на линии: поворот вправо
        // увёл бы юнит в стену.
        let mut map = Map::new(32, 8);
        for x in 0..32 {
            map.set_passable(CellCoord { x, y: 0 }, false);
        }
        let mut world = World::new(0, map);
        let height = Fixed::from_int(3);
        let mover = world
            .units
            .spawn(Vec2Fixed::new(Fixed::from_int(10), height));
        world
            .units
            .spawn(Vec2Fixed::new(Fixed::from_int(13), height));
        // Путь записан напрямую: тест про шаг, а не про поиск пути.
        world
            .units
            .get_mut(mover)
            .expect("юнит создан")
            .drive_along(vec![Vec2Fixed::new(Fixed::from_int(30), height)]);

        world.step();

        // Сделан обычный прямой шаг в 1/4.
        assert_eq!(
            position(&world, mover),
            Vec2Fixed::new(Fixed::from_ratio(41, 4), height)
        );

        for _ in 0..100 {
            world.step();
            let cell = world
                .map
                .cell_at(position(&world, mover))
                .expect("юнит на карте");
            assert!(world.map.is_passable(cell), "юнит въехал в стену");
        }
    }

    #[test]
    fn two_opposite_streams_of_vehicles_pass_through_each_other() {
        // Техника доворачивает к объезду постепенно, поэтому объезжает
        // хуже пехоты; проверяется, что потоки всё же расходятся.
        let mut world = World::new(0, Map::new(64, 64));
        let mut ids = Vec::new();
        for row in 0..5 {
            let y = 40 + row * 3;
            let west = point(20, y);
            let east = point(60, y);
            let west_id = world.units.spawn_kind(west, crate::unit::UnitKind::Vehicle);
            let east_id = world.units.spawn_kind(east, crate::unit::UnitKind::Vehicle);
            order_move(&mut world, west_id, east);
            order_move(&mut world, east_id, west);
            ids.push((west_id, east));
            ids.push((east_id, west));
        }

        for _ in 0..900 {
            world.step();
        }

        for (id, target) in ids {
            assert!(has_arrived(&world, id), "юнит {id:?} не доехал");
            assert_eq!(position(&world, id), target);
        }
    }
}
