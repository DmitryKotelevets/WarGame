//! Столкновения юнитов: пересекающиеся пары расталкиваются.
//!
//! Юнит для столкновений это круг радиуса `Unit::radius`. Два юнита
//! пересекаются, если расстояние между центрами меньше суммы радиусов
//! (касание пересечением не считается). Система `resolve_collisions`
//! раз в тик раздвигает пару до касания. Объезжать друг друга юниты учатся в `avoidance.rs`;
//! расталкивание это страховка на случай, когда объехать не вышло.
//!
//! Решения, важные для детерминизма:
//! - Толчки не применяются сразу. Сначала по старым позициям считаются
//!   толчки всех пар и складываются в список по номеру ячейки юнита,
//!   потом каждый юнит сдвигается на свою сумму. Сложение целых чисел
//!   не зависит от порядка, поэтому результат не зависит от того, какая
//!   пара и какой юнит пары обработаны первыми.
//! - Наложение делится обратно весам (`UnitStats::weight`): пехотинец
//!   отъезжает от машины почти на всё наложение, машина от него почти
//!   не сдвигается. При равных весах двое получают один и тот же вектор
//!   с разным знаком, бит в бит, и середина пары не сдвигается.
//! - У юнитов в одной точке направления нет. Случайности тут не нужно:
//!   юнит с меньшим номером уезжает в −x, с большим в +x.
//!
//! Проход за тик один. Юнит, зажатый между соседями, получает толчки
//! с разных сторон, и после прохода наложения могут остаться: толпа
//! расходится за несколько тиков. Стоящий и едущий одного веса толкаются
//! поровну, если они свои и стоящий не держит позицию.
//!
//! Стоящий враг едущему не уступает вовсе, как и свой, который держит
//! позицию: правила в `enemy_hold.rs`.
//!
//! Стены: толчок, который привёл бы центр юнита из проходимой клетки
//! в непроходимую, отменяется целиком. После толчков корпус каждого
//! юнита, и того, которого никто не толкал, выталкивается из стены
//! (`wall_push.rs`): движение и толчки могли завести его туда. Это
//! последнее, что меняет позицию за тик, поэтому после шага корпус
//! в стене не бывает.

use crate::enemy_hold::{cancel_pushes_into_holding, is_one_holding, is_push_kept, stands_firm};
use crate::fixed::Fixed;
use crate::map::Map;
use crate::spatial_grid::SpatialGrid;
use crate::unit::{UNIT_RADIUS, Unit};
use crate::vec2::Vec2Fixed;
use crate::wall_push::push_out_of_walls;
use crate::world::World;

/// Система: расталкивает пересекающихся юнитов и выталкивает корпуса
/// из стен.
///
/// `grid` должна быть построена из нынешних позиций юнитов: в `step()`
/// она строится строкой выше, между ними мир не меняется.
pub fn resolve_collisions(world: &mut World, grid: &SpatialGrid) {
    // Сосед может быть виден с расстояния «мой радиус плюс его радиус».
    // Его радиус до запроса неизвестен, поэтому берётся наибольший
    // в мире: лишних кандидатов отсеет точная проверка пары.
    let mut max_radius = Fixed::ZERO;
    for unit in world.units.iter() {
        if unit.radius > max_radius {
            max_radius = unit.radius;
        }
    }

    // Сумма толчков каждого юнита, по номеру его ячейки. У свободных
    // ячеек и у юнитов без соседей остаётся ноль. Толчки от пар
    // с тем, кто не уступает, складываются отдельно: остальные толчки могут
    // быть отменены, эти нет.
    let mut kept_pushes = vec![Vec2Fixed::ZERO; world.units.slot_count()];
    let mut other_pushes = vec![Vec2Fixed::ZERO; world.units.slot_count()];

    // Проход 1: только чтение. Позиции у всех пар старые.
    for unit in world.units.iter() {
        let neighbours = grid.units_in_radius(unit.position, unit.radius + max_radius);
        for neighbour_id in neighbours {
            // Каждая пара считается один раз, со стороны меньшего
            // номера. Заодно отбрасывается сам юнит.
            if neighbour_id.index <= unit.id.index {
                continue;
            }
            let neighbour = match world.units.get(neighbour_id) {
                Some(neighbour) => neighbour,
                None => panic!(
                    "resolve_collisions: grid holds {neighbour_id:?}, the world does not: \
                     the grid is stale"
                ),
            };

            let (unit_push, neighbour_push) = pair_pushes(
                unit,
                world.game_data.unit_stats(unit.kind).weight,
                neighbour,
                world.game_data.unit_stats(neighbour.kind).weight,
            );
            let unit_slot = push_slot(unit.id.index);
            let neighbour_slot = push_slot(neighbour_id.index);
            let pushes = if is_push_kept(unit, neighbour) {
                &mut kept_pushes
            } else {
                &mut other_pushes
            };
            pushes[unit_slot] = pushes[unit_slot] + unit_push;
            pushes[neighbour_slot] = pushes[neighbour_slot] + neighbour_push;
        }
    }

    // Проход 2: тоже только чтение юнитов. Толчки не вдавливают
    // юнита в того, кто не уступает.
    cancel_pushes_into_holding(
        &world.units,
        grid,
        max_radius,
        &kept_pushes,
        &mut other_pushes,
    );

    // Проход 3: каждый юнит сдвигается на свою сумму толчков, потом
    // прочь от стен.
    // `world.map` и `world.units` это разные поля, поэтому карту можно
    // читать, пока юниты меняются.
    let map = &world.map;
    for unit in world.units.iter_mut() {
        let slot = push_slot(unit.id.index);
        let push = kept_pushes[slot] + other_pushes[slot];
        let pushed_to = unit.position + push;
        if !push_is_blocked(map, unit.position, pushed_to) {
            unit.position = pushed_to;
        }
        unit.position = push_out_of_walls(map, unit.position, UNIT_RADIUS);
    }
}

/// Толчки обоих юнитов пары: первого, потом второго. Если юниты
/// не пересекаются, оба толчка нулевые.
fn pair_pushes(
    first: &Unit,
    first_weight: Fixed,
    second: &Unit,
    second_weight: Fixed,
) -> (Vec2Fixed, Vec2Fixed) {
    let offset = second.position - first.position;
    let distance = offset.length();
    let radius_sum = first.radius + second.radius;
    // Касание (расстояние равно сумме радиусов) это не пересечение.
    if distance >= radius_sum {
        return (Vec2Fixed::ZERO, Vec2Fixed::ZERO);
    }

    // Вместе они расходятся ровно до касания (с точностью до округления
    // к нулю).
    let overlap = radius_sum - distance;
    let (first_share, second_share) = if is_one_holding(first, second) {
        // Кто не уступает, не двигается, другой отъезжает на всё наложение.
        if stands_firm(first, second) {
            (Fixed::ZERO, overlap)
        } else {
            (overlap, Fixed::ZERO)
        }
    } else if stands_firm(first, second) && stands_firm(second, first) {
        // Двое, кто не уступает, расходятся поровну, вес не важен: иначе
        // машина, вставшая вплотную к пехоте врага, отодвигала бы её
        // и всё-таки сдвигала строй.
        let half = overlap / Fixed::from_int(2);
        (half, half)
    } else {
        // Каждому достаётся доля чужого веса в общем: чем тяжелее сосед,
        // тем дальше отъезжаю я.
        let weight_sum = first_weight + second_weight;
        (
            overlap * second_weight / weight_sum,
            overlap * first_weight / weight_sum,
        )
    };

    // Направление от первого ко второму. У юнитов в одной точке его нет:
    // второй (с большим номером) едет в +x, первый в −x.
    let direction = match offset.normalize() {
        Some(direction) => direction,
        None => Vec2Fixed::new(Fixed::ONE, Fixed::ZERO),
    };

    // Сначала направление длины 1, потом умножение на долю наложения.
    // Обратный порядок (как в `movement.rs`) у почти совпавших юнитов дал бы
    // ноль: короткий вектор, умноженный на число меньше 1, округляется
    // до нуля, и пара не разошлась бы.
    (
        Vec2Fixed::ZERO - direction.scale(first_share),
        direction.scale(second_share),
    )
}

/// Отменяется ли сдвиг из точки `from` в точку `to`: да, если `to`
/// лежит в непроходимой клетке, а `from` нет.
fn push_is_blocked(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> bool {
    let to_cell = match map.cell_at(to) {
        Some(cell) => cell,
        // Вне карты препятствий нет (временное правило из шага 4.9).
        None => return false,
    };
    if map.is_passable(to_cell) {
        return false;
    }
    // Юнит, уже стоящий в стене, двигать можно: иначе он не вышел бы
    // из неё никогда (решение № 39).
    match map.cell_at(from) {
        Some(from_cell) => map.is_passable(from_cell),
        None => true,
    }
}

/// Место юнита в списке толчков по номеру его ячейки.
fn push_slot(index: u32) -> usize {
    match usize::try_from(index) {
        Ok(slot) => slot,
        // Возможно только на 16-битной платформе, игра на таких не идёт.
        Err(_) => panic!("resolve_collisions: unit index does not fit in usize"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::test_maps::map_from;
    use crate::unit::{UnitId, UnitKind};
    use proptest::prelude::*;

    /// Точка с координатами в четвертях единицы: `quarters(5, -2)` это
    /// (1,25; -0,5). Четверть записывается в `Fixed` точно.
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    fn position(world: &World, id: UnitId) -> Vec2Fixed {
        world.units.get(id).expect("юнит никто не удалял").position
    }

    fn distance(world: &World, a: UnitId, b: UnitId) -> Fixed {
        (position(world, a) - position(world, b)).length()
    }

    /// Наименьшее расстояние, при котором два юнита радиуса 1 в тестах
    /// считаются разошедшимися: 2 минус допуск. Допуск нужен, потому
    /// что толчок округляется к нулю и может не добрать до касания.
    fn touching_distance() -> Fixed {
        Fixed::from_int(2) - Fixed::from_ratio(1, 100)
    }

    /// Приказывает юниту идти в точку; приказ сработает в ближайшем шаге.
    fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
    }

    #[test]
    fn distant_units_are_not_pushed() {
        let mut world = World::new(0, Map::new(16, 16));
        let a = world.units.spawn(Vec2Fixed::from_ints(5, 5));
        let b = world.units.spawn(Vec2Fixed::from_ints(20, 9));

        world.step();

        assert_eq!(position(&world, a), Vec2Fixed::from_ints(5, 5));
        assert_eq!(position(&world, b), Vec2Fixed::from_ints(20, 9));
    }

    #[test]
    fn touching_units_are_not_pushed() {
        // Расстояние ровно 2, сумма радиусов тоже 2: это касание.
        let mut world = World::new(0, Map::new(16, 16));
        let a = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let b = world.units.spawn(Vec2Fixed::from_ints(12, 10));

        world.step();

        assert_eq!(position(&world, a), Vec2Fixed::from_ints(10, 10));
        assert_eq!(position(&world, b), Vec2Fixed::from_ints(12, 10));
    }

    #[test]
    fn overlapping_pair_is_pushed_apart_by_half_the_overlap_each() {
        // Расстояние 1, наложение 1: каждый отъезжает на 1/2.
        let mut world = World::new(0, Map::new(16, 16));
        let a = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let b = world.units.spawn(Vec2Fixed::from_ints(11, 10));

        world.step();

        assert_eq!(position(&world, a), quarters(38, 40));
        assert_eq!(position(&world, b), quarters(46, 40));
    }

    #[test]
    fn diagonal_overlap_is_resolved_and_the_middle_stays() {
        let mut world = World::new(0, Map::new(16, 16));
        let a = world.units.spawn(quarters(40, 40));
        let b = world.units.spawn(quarters(43, 42));
        let sum_before = position(&world, a) + position(&world, b);

        world.step();

        assert!(distance(&world, a, b) >= touching_distance());
        // Толчки пары равны бит в бит, поэтому сумма позиций (а с ней
        // и середина) не меняется вовсе, без допуска.
        assert_eq!(position(&world, a) + position(&world, b), sum_before);
    }

    #[test]
    fn units_in_the_same_point_part_along_the_x_axis() {
        let mut world = World::new(0, Map::new(16, 16));
        let lower = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let higher = world.units.spawn(Vec2Fixed::from_ints(10, 10));

        world.step();

        assert_eq!(position(&world, lower), Vec2Fixed::from_ints(9, 10));
        assert_eq!(position(&world, higher), Vec2Fixed::from_ints(11, 10));
    }

    #[test]
    fn pushes_from_both_sides_cancel_out() {
        // Три юнита в ряд через 1: крайние друг друга только касаются,
        // средний получает два равных встречных толчка.
        let mut world = World::new(0, Map::new(16, 16));
        let left = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let middle = world.units.spawn(Vec2Fixed::from_ints(11, 10));
        let right = world.units.spawn(Vec2Fixed::from_ints(12, 10));

        world.step();

        assert_eq!(position(&world, left), quarters(38, 40));
        assert_eq!(position(&world, middle), Vec2Fixed::from_ints(11, 10));
        assert_eq!(position(&world, right), quarters(50, 40));
    }

    #[test]
    fn result_does_not_depend_on_unit_order() {
        // Одни и те же три точки, но юниты созданы в обратном порядке:
        // каждая точка должна уехать туда же.
        let points = [quarters(40, 40), quarters(44, 42), quarters(42, 45)];

        let mut forward = World::new(0, Map::new(16, 16));
        let mut forward_ids = Vec::new();
        for point in points {
            forward_ids.push(forward.units.spawn(point));
        }

        let mut backward = World::new(0, Map::new(16, 16));
        let mut backward_ids = Vec::new();
        for point in points.iter().rev() {
            backward_ids.push(backward.units.spawn(*point));
        }

        forward.step();
        backward.step();

        for number in 0..3 {
            let moved_forward = position(&forward, forward_ids[number]);
            let moved_backward = position(&backward, backward_ids[2 - number]);
            assert_eq!(moved_forward, moved_backward);
            // Все три пересекались: на месте не остался никто.
            assert_ne!(moved_forward, points[number]);
        }
    }

    #[test]
    fn head_on_units_never_overlap() {
        // Встречные объезжают друг друга (`avoidance.rs`, шаг 6.3);
        // здесь проверяется только, что по дороге они не накладываются.
        let mut world = World::new(0, Map::new(64, 64));
        let left = world.units.spawn(Vec2Fixed::from_ints(20, 20));
        let right = world.units.spawn(Vec2Fixed::from_ints(40, 20));
        order_move(&mut world, left, Vec2Fixed::from_ints(40, 20));
        order_move(&mut world, right, Vec2Fixed::from_ints(20, 20));

        for _ in 0..200 {
            world.step();
            assert!(distance(&world, left, right) >= touching_distance());
        }
    }

    #[test]
    fn unit_arriving_at_an_occupied_point_settles_next_to_the_occupant() {
        let mut world = World::new(0, Map::new(64, 64));
        let target = Vec2Fixed::from_ints(30, 20);
        let stander = world.units.spawn(target);
        let mover = world.units.spawn(Vec2Fixed::from_ints(20, 20));
        order_move(&mut world, mover, target);

        for _ in 0..200 {
            world.step();
        }

        // Приехавший вытеснил стоявшего и сам встал у цели.
        let moved = world.units.get(mover).expect("юнит никто не удалял");
        assert!(moved.path.is_empty());
        assert!((moved.position - target).length() <= Fixed::ONE);
        assert!(distance(&world, stander, mover) >= touching_distance());

        // Мир успокоился: дальше ничего не меняется, кроме номера тика.
        let settled_stander = position(&world, stander);
        let settled_mover = position(&world, mover);
        for _ in 0..10 {
            world.step();
        }
        assert_eq!(position(&world, stander), settled_stander);
        assert_eq!(position(&world, mover), settled_mover);
    }

    #[test]
    fn crowd_in_one_spot_spreads_out() {
        // 30 юнитов на пятачке 2,5 на 3 единицы, все в разных точках.
        let mut world = World::new(0, Map::new(64, 64));
        let mut ids = Vec::new();
        for number in 0..30 {
            let point = quarters(240 + (number * 7) % 11, 240 + (number * 5) % 13);
            ids.push(world.units.spawn(point));
        }

        for _ in 0..300 {
            world.step();
        }

        for first in 0..ids.len() {
            for second in (first + 1)..ids.len() {
                let gap = distance(&world, ids[first], ids[second]);
                assert!(
                    gap >= touching_distance(),
                    "юниты {first} и {second} наложены: расстояние {gap:?}"
                );
            }
        }
    }

    #[test]
    fn push_into_a_wall_is_cancelled() {
        // Стена это клетка (1, 1): x от 2 до 4, y от 2 до 4.
        let map = map_from(&["....", ".#..", "...."]);
        let mut world = World::new(0, map);
        // Толчок на 1/2 влево привёл бы первого в стену (x = 3,75).
        let near_wall = world.units.spawn(quarters(17, 12));
        let other = world.units.spawn(quarters(21, 12));

        world.step();

        // Толчок соседа отменён, а из стены корпус вытолкнут: от неё
        // (x = 4) до центра теперь ровно радиус.
        assert_eq!(position(&world, near_wall), quarters(20, 12));
        // Второй свой толчок получил.
        assert_eq!(position(&world, other), quarters(23, 12));
    }

    #[test]
    fn unit_inside_a_wall_can_still_be_pushed() {
        // Юнит, оказавшийся в стене, должен суметь из неё выйти
        // (решение № 39), поэтому его толчки не отменяются.
        let map = map_from(&["....", ".#..", "...."]);
        let mut world = World::new(0, map);
        let in_wall = world.units.spawn(quarters(12, 12));
        let other = world.units.spawn(quarters(16, 12));

        world.step();

        assert_eq!(position(&world, in_wall), quarters(10, 12));
        // Второй стоит вне стены: его корпус из неё вытолкнут.
        assert_eq!(position(&world, other), quarters(20, 12));
    }

    #[test]
    fn unit_marked_for_removal_still_pushes_this_tick() {
        let mut world = World::new(0, Map::new(16, 16));
        let stays = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let dies = world.units.spawn(Vec2Fixed::from_ints(11, 10));
        world.units.mark_for_removal(dies);

        world.step();

        assert_eq!(world.units.get(dies), None);
        assert_eq!(position(&world, stays), quarters(38, 40));
    }

    #[test]
    fn worlds_that_differ_only_in_radius_have_different_hashes() {
        let mut first = World::new(0, Map::new(16, 16));
        first.units.spawn(Vec2Fixed::from_ints(10, 10));

        let mut second = World::new(0, Map::new(16, 16));
        let id = second.units.spawn(Vec2Fixed::from_ints(10, 10));
        let unit = second.units.get_mut(id).expect("юнит только что создан");
        unit.radius = Fixed::from_int(2);

        assert_ne!(first.hash(), second.hash());
    }

    #[test]
    fn bigger_radius_collides_from_farther_away() {
        // Расстояние 3: для двух юнитов радиуса 1 это далеко, но у одного
        // радиус 3, сумма 4, наложение 1.
        let mut world = World::new(0, Map::new(16, 16));
        let big = world.units.spawn(Vec2Fixed::from_ints(10, 10));
        let small = world.units.spawn(Vec2Fixed::from_ints(13, 10));
        let unit = world.units.get_mut(big).expect("юнит только что создан");
        unit.radius = Fixed::from_int(3);

        world.step();

        assert_eq!(position(&world, big), quarters(38, 40));
        assert_eq!(position(&world, small), quarters(54, 40));
    }

    /// Пехотинец и машина на расстоянии 1 (наложение 1). Отдаёт, на сколько
    /// каждый сдвинулся за один шаг: пехотинец, потом машина.
    fn shifts_of_infantry_and_vehicle(infantry_first: bool) -> (Fixed, Fixed) {
        let infantry_start = Vec2Fixed::from_ints(10, 10);
        let vehicle_start = Vec2Fixed::from_ints(11, 10);
        let mut world = World::new(0, Map::new(16, 16));
        let infantry;
        let vehicle;
        if infantry_first {
            infantry = world.units.spawn(infantry_start);
            vehicle = world.units.spawn_kind(vehicle_start, UnitKind::Vehicle);
        } else {
            vehicle = world.units.spawn_kind(vehicle_start, UnitKind::Vehicle);
            infantry = world.units.spawn(infantry_start);
        }
        world.step();
        assert!(distance(&world, infantry, vehicle) >= touching_distance());
        (
            position(&world, infantry).x - infantry_start.x,
            position(&world, vehicle).x - vehicle_start.x,
        )
    }

    #[test]
    fn vehicle_pushes_infantry_and_not_the_other_way_round() {
        let (infantry, vehicle) = shifts_of_infantry_and_vehicle(true);
        // Веса 1 и 20: пехотинцу 20/21 наложения, машине 1/21.
        let tolerance = Fixed::from_ratio(1, 100_000);
        assert!((infantry + Fixed::from_ratio(20, 21)).abs() < tolerance);
        assert!((vehicle - Fixed::from_ratio(1, 21)).abs() < tolerance);
    }

    #[test]
    fn weight_shares_do_not_depend_on_unit_order() {
        assert_eq!(
            shifts_of_infantry_and_vehicle(true),
            shifts_of_infantry_and_vehicle(false)
        );
    }

    #[test]
    fn two_vehicles_share_the_overlap_equally() {
        // Важно отношение весов, а не сам вес: две тяжёлые машины
        // расходятся так же, как два пехотинца.
        let mut world = World::new(0, Map::new(16, 16));
        let a = world
            .units
            .spawn_kind(Vec2Fixed::from_ints(10, 10), UnitKind::Vehicle);
        let b = world
            .units
            .spawn_kind(Vec2Fixed::from_ints(11, 10), UnitKind::Vehicle);

        world.step();

        assert_eq!(position(&world, a), quarters(38, 40));
        assert_eq!(position(&world, b), quarters(46, 40));
    }

    #[test]
    fn vehicle_drives_through_a_standing_soldier_without_losing_its_line() {
        // Пехотинец стоит у самой точки приказа: машина занимает её,
        // а он уступает.
        let mut world = World::new(0, Map::new(64, 64));
        let target = Vec2Fixed::from_ints(40, 20);
        let soldier = world.units.spawn(target);
        let vehicle = world
            .units
            .spawn_kind(Vec2Fixed::from_ints(20, 20), UnitKind::Vehicle);
        order_move(&mut world, vehicle, target);

        for _ in 0..300 {
            world.step();
        }

        let off_target = (position(&world, vehicle) - target).length();
        assert!(off_target <= Fixed::from_ratio(1, 4), "{off_target:?}");
        assert!(distance(&world, soldier, vehicle) >= touching_distance());
    }

    proptest! {
        /// На ровной карте толчки пары гасят друг друга, поэтому сумма
        /// позиций всех юнитов после прохода та же бит в бит.
        #[test]
        fn sum_of_positions_is_preserved(
            points in prop::collection::vec((0i32..160, 0i32..160), 0..20),
        ) {
            let mut world = World::new(0, Map::new(32, 32));
            for (x, y) in &points {
                world.units.spawn(quarters(*x, *y));
            }
            let mut sum_before = Vec2Fixed::ZERO;
            for unit in world.units.iter() {
                sum_before = sum_before + unit.position;
            }

            let grid = SpatialGrid::build(&world.map, &world.units);
            resolve_collisions(&mut world, &grid);

            let mut sum_after = Vec2Fixed::ZERO;
            for unit in world.units.iter() {
                sum_after = sum_after + unit.position;
            }
            prop_assert_eq!(sum_after, sum_before);
        }
    }
}
