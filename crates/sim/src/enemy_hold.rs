//! Кто не уступает дорогу: стоящий враг и стоящий свой, который держит
//! позицию (`Stance::HoldPosition`). Такого нельзя ни сдвинуть, ни пройти
//! сквозь сомкнутый строй таких.
//!
//! Остальных своих юнит расталкивает (`collision.rs`), и для своих это удобно:
//! толпа не запирает сама себя. С врагом так нельзя: любой отряд проезжал
//! бы сквозь строй противника, раздвигая его. А режим «держать позицию»
//! нужен как раз затем, чтобы так же стоять и среди своих. Кто кому
//! не уступает, решает `stands_firm`, правила для врагов и своих одни:
//!
//! 1. В паре, где не уступает один, другой отъезжает на всё наложение,
//!    а этот не двигается. Вес не важен.
//! 2. Остальные толчки не вдавливают юнита глубже в того, кто ему
//!    не уступает: остаётся только та часть толчка, что ведёт вдоль
//!    него, а между двумя такими не остаётся ничего. Без этого строй
//!    не сдвигается, но протекает: задние вдавливают передних в щели
//!    между стоящими. Так же отменяется толчок в стену. Правило защищает
//!    и того, кто сам стоит: иначе задние проталкивали бы сквозь строй
//!    тех, кто упёрся и остановился (`blocked_stop.rs`).
//!
//! Стоит тот, у кого путь пуст, в том числе ждущий путь в очереди,
//! и танк с выбитой гусеницей, куда бы он ни ехал.
//! Возвращающийся на пост едет. Если оба врага едут, наложение делится
//! по весу, как у обычных своих. Если не уступают оба, то поровну,
//! и отменить такой толчок нельзя: иначе двое, оказавшиеся в одной точке,
//! не разошлись бы.
//!
//! Обмен местами в группе (`place_swap.rs`) удерживающего с места снимает:
//! его место тут же занимает сосед, а без обмена отряд запирал бы сам себя.
//!
//! Для детерминизма: оба правила смотрят только на позиции до толчков,
//! поэтому результат не зависит от порядка обхода.

use crate::avoidance::slot_of;
use crate::fixed::Fixed;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::unit::Unit;
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;

/// Стоит ли юнит: ехать ему сейчас некуда или не на чем.
pub fn is_standing(unit: &Unit) -> bool {
    unit.path.is_empty() || !unit.can_drive()
}

/// Не уступает ли `unit` дорогу юниту `other`: он стоит, и это враг
/// или свой, который держит позицию.
pub fn stands_firm(unit: &Unit, other: &Unit) -> bool {
    is_standing(unit) && (unit.side != other.side || is_holding_position(unit))
}

fn is_holding_position(unit: &Unit) -> bool {
    match unit.stance {
        Stance::HoldPosition => true,
        Stance::Defensive | Stance::HoldFire | Stance::Aggressive => false,
    }
}

/// Действует ли на пару правило 1: один не уступает, другой уступает.
pub fn is_one_holding(first: &Unit, second: &Unit) -> bool {
    stands_firm(first, second) != stands_firm(second, first)
}

/// Остаётся ли толчок пары в силе при любом исходе правила 2: хотя бы один
/// не уступает.
pub fn is_push_kept(first: &Unit, second: &Unit) -> bool {
    stands_firm(first, second) || stands_firm(second, first)
}

/// Правило 2: оставляет в `other_pushes` только то, что не вдавливает
/// юнита глубже в того, кто ему не уступает.
///
/// `kept_pushes` это толчки пар, для которых верно `is_push_kept`. Оба списка
/// идут по номеру ячейки юнита. `grid` построена из нынешних позиций,
/// `max_radius` это наибольший радиус юнита в мире.
pub fn cancel_pushes_into_holding(
    units: &UnitStore,
    grid: &SpatialGrid,
    max_radius: Fixed,
    kept_pushes: &[Vec2Fixed],
    other_pushes: &mut [Vec2Fixed],
) {
    for unit in units.iter() {
        let slot = slot_of(unit);
        if other_pushes[slot] == Vec2Fixed::ZERO {
            continue;
        }
        // Где юнит окажется без остальных толчков.
        let without = unit.position + kept_pushes[slot];
        let push = other_pushes[slot];
        let blocking = holding_in_the_way(units, grid, max_radius, unit, without, push);
        other_pushes[slot] = match blocking.as_slice() {
            [] => push,
            // Такой один: остаётся та часть толчка, что ведёт вдоль него.
            // Она не должна упереться в следующего.
            [holding] => {
                let along = without_part_towards(push, *holding - without);
                if holding_in_the_way(units, grid, max_radius, unit, without, along).is_empty() {
                    along
                } else {
                    Vec2Fixed::ZERO
                }
            }
            // Юнит между двумя и больше: сдвигать его некуда.
            _ => Vec2Fixed::ZERO,
        };
    }
}

/// Позиции тех, кто не уступает юниту `unit` и в кого толчок `push` из точки `without`
/// вдавил бы юнита глубже, чем он там уже сидит.
fn holding_in_the_way(
    units: &UnitStore,
    grid: &SpatialGrid,
    max_radius: Fixed,
    unit: &Unit,
    without: Vec2Fixed,
    push: Vec2Fixed,
) -> Vec<Vec2Fixed> {
    let with = without + push;
    let mut found = Vec::new();
    for id in grid.units_in_radius(with, unit.radius + max_radius) {
        let other = match units.get(id) {
            Some(other) => other,
            None => panic!(
                "cancel_pushes_into_holding: grid holds {id:?}, the store does not: \
                 the grid is stale"
            ),
        };
        if other.id == unit.id || !stands_firm(other, unit) {
            continue;
        }
        let distance = (with - other.position).length();
        // Толчок вдоль него или прочь от него не мешает, даже если
        // наложение ещё осталось.
        if distance < unit.radius + other.radius && distance < (without - other.position).length() {
            found.push(other.position);
        }
    }
    found
}

/// Вектор `push` без той части, что направлена вдоль `towards`.
fn without_part_towards(push: Vec2Fixed, towards: Vec2Fixed) -> Vec2Fixed {
    match towards.normalize() {
        Some(direction) => push - direction.scale(direction.dot(push)),
        // Юнит ровно в центре соседа: «вдоль» не определено.
        None => Vec2Fixed::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::resolve_collisions;
    use crate::command::Command;
    use crate::map::Map;
    use crate::path_queue::PathRequest;
    use crate::test_maps::{disable_chase, make_tough};
    use crate::unit::{Side, UnitId, UnitKind, UnitState};
    use crate::world::World;
    use proptest::prelude::*;

    /// Точка в четвертях единицы: `quarters(5, -2)` это (1,25; -0,5).
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    fn position(world: &World, id: UnitId) -> Vec2Fixed {
        unit(world, id).position
    }

    /// Юнит, который едет по приказу далеко в +x.
    fn spawn_moving(world: &mut World, at: Vec2Fixed, kind: UnitKind, side: Side) -> UnitId {
        let id = world.create_unit(at, kind, side);
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.drive_along(vec![Vec2Fixed::from_ints(60, 10)]);
        id
    }

    /// Один вызов столкновений, без остального шага.
    fn collide(world: &mut World) {
        let grid = SpatialGrid::build(&world.map, &world.units);
        resolve_collisions(world, &grid);
    }

    fn flat_world() -> World {
        World::new(0, Map::new(64, 64))
    }

    #[test]
    fn moving_vehicle_takes_the_whole_overlap_from_a_standing_soldier() {
        for soldier_first in [true, false] {
            let mut world = flat_world();
            let soldier;
            let vehicle;
            if soldier_first {
                soldier = world.create_unit(quarters(44, 40), UnitKind::Infantry, Side::Second);
                vehicle =
                    spawn_moving(&mut world, quarters(40, 40), UnitKind::Vehicle, Side::First);
            } else {
                vehicle =
                    spawn_moving(&mut world, quarters(40, 40), UnitKind::Vehicle, Side::First);
                soldier = world.create_unit(quarters(44, 40), UnitKind::Infantry, Side::Second);
            }

            collide(&mut world);

            // Расстояние было 1, до касания не хватает ещё единицы.
            assert_eq!(position(&world, soldier), quarters(44, 40));
            assert_eq!(position(&world, vehicle), quarters(36, 40));
        }
    }

    #[test]
    fn other_pairs_still_share_the_overlap() {
        // Едет ли первый, едет ли второй, стороны. Наложение 1 пополам.
        for (first_moves, second_moves, second_side) in [
            (true, true, Side::Second),
            (false, false, Side::Second),
            (true, false, Side::First),
            (false, true, Side::First),
        ] {
            let mut world = flat_world();
            let mut ids = Vec::new();
            for (moves, x, side) in [
                (first_moves, 40, Side::First),
                (second_moves, 44, second_side),
            ] {
                let at = quarters(x, 40);
                ids.push(if moves {
                    spawn_moving(&mut world, at, UnitKind::Infantry, side)
                } else {
                    world.create_unit(at, UnitKind::Infantry, side)
                });
            }

            collide(&mut world);

            let case = (first_moves, second_moves, second_side);
            assert_eq!(position(&world, ids[0]), quarters(38, 40), "{case:?}");
            assert_eq!(position(&world, ids[1]), quarters(46, 40), "{case:?}");
        }
    }

    #[test]
    fn unit_waiting_for_a_path_holds_its_ground() {
        let mut world = flat_world();
        let waiting = world.create_unit(quarters(44, 40), UnitKind::Infantry, Side::Second);
        world
            .units
            .get_mut(waiting)
            .expect("юнит только что создан")
            .state = UnitState::Moving;
        world.path_queue.add(PathRequest {
            unit: waiting,
            target: quarters(80, 40),
            after: Vec::new(),
        });
        spawn_moving(&mut world, quarters(40, 40), UnitKind::Vehicle, Side::First);

        collide(&mut world);

        assert_eq!(position(&world, waiting), quarters(44, 40));
    }

    #[test]
    fn unit_returning_to_its_post_does_not_hold() {
        let mut world = flat_world();
        let returning = world.create_unit(quarters(44, 40), UnitKind::Infantry, Side::Second);
        let unit = world
            .units
            .get_mut(returning)
            .expect("юнит только что создан");
        let post = quarters(80, 40);
        unit.state = UnitState::Returning { post };
        unit.path = vec![post];
        let mover = spawn_moving(
            &mut world,
            quarters(40, 40),
            UnitKind::Infantry,
            Side::First,
        );

        collide(&mut world);

        assert_eq!(position(&world, mover), quarters(38, 40));
        assert_eq!(position(&world, returning), quarters(46, 40));
    }

    #[test]
    fn friend_cannot_push_a_unit_into_a_standing_enemy() {
        // Враг ровно в касании справа, свой налезает слева на 1.
        let mut world = flat_world();
        let enemy = world.create_unit(quarters(48, 40), UnitKind::Infantry, Side::Second);
        let mover = spawn_moving(
            &mut world,
            quarters(40, 40),
            UnitKind::Infantry,
            Side::First,
        );
        let friend = spawn_moving(
            &mut world,
            quarters(36, 40),
            UnitKind::Infantry,
            Side::First,
        );

        collide(&mut world);

        assert_eq!(position(&world, enemy), quarters(48, 40));
        assert_eq!(position(&world, mover), quarters(40, 40));
        // Свою половину толчка сосед получил: он от врага отъезжает.
        assert_eq!(position(&world, friend), quarters(34, 40));
    }

    #[test]
    fn friend_can_push_a_unit_away_from_a_standing_enemy() {
        // Враг и свой оба справа: один наложен на 1/2, другой на 1.
        let mut world = flat_world();
        world.create_unit(quarters(46, 40), UnitKind::Infantry, Side::Second);
        let mover = spawn_moving(
            &mut world,
            quarters(40, 40),
            UnitKind::Infantry,
            Side::First,
        );
        spawn_moving(
            &mut world,
            quarters(44, 40),
            UnitKind::Infantry,
            Side::First,
        );

        collide(&mut world);

        // 1/2 от врага и ещё 1/2 от своего.
        assert_eq!(position(&world, mover), quarters(36, 40));
    }

    #[test]
    fn push_is_cancelled_only_by_a_standing_enemy() {
        // Как в тесте выше: слева свой налезает на 1, справа сосед ровно
        // в касании. Толчок отменяет только стоящий враг, и неважно, едет
        // ли сам юнит.
        for (unit_moves, neighbour_moves, neighbour_side, is_cancelled) in [
            (true, true, Side::Second, false),
            (true, false, Side::First, false),
            (false, false, Side::First, false),
            (false, false, Side::Second, true),
        ] {
            let mut world = flat_world();
            let mut ids = Vec::new();
            for (moves, x, side) in [
                (unit_moves, 40, Side::First),
                (neighbour_moves, 48, neighbour_side),
                (unit_moves, 36, Side::First),
            ] {
                let at = quarters(x, 40);
                ids.push(if moves {
                    spawn_moving(&mut world, at, UnitKind::Infantry, side)
                } else {
                    world.create_unit(at, UnitKind::Infantry, side)
                });
            }

            collide(&mut world);

            let case = (unit_moves, neighbour_moves, neighbour_side);
            let expected = if is_cancelled { 40 } else { 42 };
            assert_eq!(position(&world, ids[0]), quarters(expected, 40), "{case:?}");
        }
    }

    #[test]
    fn two_standing_enemies_part_equally_whatever_their_weight() {
        let mut world = flat_world();
        let vehicle = world.create_unit(quarters(40, 40), UnitKind::Vehicle, Side::First);
        let infantry = world.create_unit(quarters(44, 40), UnitKind::Infantry, Side::Second);
        collide(&mut world);
        let vehicle_shift = quarters(40, 40).x - position(&world, vehicle).x;
        let infantry_shift = position(&world, infantry).x - quarters(44, 40).x;
        assert!(vehicle_shift > Fixed::ZERO);
        assert_eq!(vehicle_shift, infantry_shift);
    }

    #[test]
    fn push_past_a_single_enemy_keeps_the_part_that_leads_along_it() {
        // Враг справа вплотную, свой толкает слева снизу. Вправо нельзя,
        // а вверх, вдоль врага, можно: так толпа растекается перед строем.
        let mut world = flat_world();
        let unit = world.create_unit(quarters(40, 40), UnitKind::Infantry, Side::First);
        let enemy = world.create_unit(quarters(48, 40), UnitKind::Infantry, Side::Second);
        world.create_unit(quarters(36, 36), UnitKind::Infantry, Side::First);
        collide(&mut world);
        assert_eq!(position(&world, unit).x, quarters(40, 40).x);
        assert!(position(&world, unit).y > quarters(40, 40).y);
        assert_eq!(position(&world, enemy), quarters(48, 40));
    }

    #[test]
    fn small_mixed_crowd_in_one_spot_spreads_out() {
        // Юниты двух сторон созданы друг в друге. Большая куча так
        // разойтись может не до конца: свои, зажатые врагами со всех
        // сторон, остаются внахлёст.
        let mut world = flat_world();
        make_tough(&mut world);
        let mut ids = Vec::new();
        for (number, side) in [Side::First, Side::Second, Side::First, Side::Second]
            .into_iter()
            .enumerate()
        {
            let number = i32::try_from(number).expect("номер меньше пяти");
            let at = quarters(240 + number, 240 + (number * 3) % 4);
            ids.push(world.create_unit(at, UnitKind::Infantry, side));
        }
        for _ in 0..600 {
            world.step();
        }
        let touching = Fixed::from_int(2) - Fixed::from_ratio(1, 100);
        for first in 0..ids.len() {
            for second in (first + 1)..ids.len() {
                let gap = (position(&world, ids[first]) - position(&world, ids[second])).length();
                assert!(gap >= touching, "{first} и {second}: {gap:?}");
            }
        }
    }

    #[test]
    fn friend_can_push_a_squeezed_unit_out_from_between_two_enemies() {
        // Враги слева и справа в 1,5: их толчки гасят друг друга,
        // и наложение остаётся. Свой снизу толкает вверх, наружу.
        let mut world = flat_world();
        world.create_unit(quarters(34, 40), UnitKind::Infantry, Side::Second);
        world.create_unit(quarters(46, 40), UnitKind::Infantry, Side::Second);
        let squeezed = spawn_moving(
            &mut world,
            quarters(40, 40),
            UnitKind::Infantry,
            Side::First,
        );
        spawn_moving(
            &mut world,
            quarters(40, 36),
            UnitKind::Infantry,
            Side::First,
        );

        collide(&mut world);

        assert_eq!(position(&world, squeezed), quarters(40, 42));
    }

    #[test]
    fn push_from_the_holding_enemy_counts_when_looking_for_the_next_one() {
        // Стоящий враг слева отодвигает юнита на 1/2 вправо, свой толкает
        // туда же ещё на 1/2. До второго врага 2,75: каждый толчок
        // по отдельности до него не доводит, вместе они бы вдавили.
        let mut world = flat_world();
        world.create_unit(quarters(34, 40), UnitKind::Infantry, Side::Second);
        world.create_unit(quarters(51, 40), UnitKind::Infantry, Side::Second);
        let mover = spawn_moving(
            &mut world,
            quarters(40, 40),
            UnitKind::Infantry,
            Side::First,
        );
        spawn_moving(
            &mut world,
            quarters(36, 40),
            UnitKind::Infantry,
            Side::First,
        );

        collide(&mut world);

        // Остался только толчок от врага.
        assert_eq!(position(&world, mover), quarters(42, 40));
    }

    #[test]
    fn nobody_gets_through_a_standing_line() {
        for attacker in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut world = flat_world();
            make_tough(&mut world);
            disable_chase(&mut world);
            // Шеренга с шагом строя, 2,5 м: 31 пехотинец на 75 м,
            // за 1200 тиков её не обогнуть.
            let mut line = Vec::new();
            for number in 0..31 {
                let at = quarters(240, 106 + number * 10);
                line.push((world.create_unit(at, UnitKind::Infantry, Side::Second), at));
            }
            let mut group = Vec::new();
            for number in 0..25 {
                let at = quarters(200 - (number / 5) * 10, 236 + (number % 5) * 10);
                group.push(world.create_unit(at, attacker, Side::First));
            }
            world.schedule_command(
                world.tick,
                Command::MoveGroup {
                    // Копия списка: команда забирает его себе, а тесту
                    // он нужен и после приказа.
                    units: group.clone(),
                    target: quarters(400, 256),
                },
            );

            for _ in 0..1200 {
                world.step();
            }

            for (id, at) in &line {
                assert_eq!(position(&world, *id), *at, "{attacker:?}");
            }
            let mut nearest = Fixed::ZERO;
            for id in &group {
                let x = position(&world, *id).x;
                assert!(x < Fixed::from_int(60), "{attacker:?} прошёл: {x:?}");
                if x > nearest {
                    nearest = x;
                }
            }
            // Группа доехала и упёрлась, а не застряла по дороге.
            assert!(nearest > Fixed::from_int(57), "{attacker:?}: {nearest:?}");
        }
    }

    proptest! {
        /// Те же юниты двух сторон, созданные в обратном порядке,
        /// оказываются в тех же точках.
        #[test]
        fn result_does_not_depend_on_unit_order(
            // Точки разные (ключи `btree_map` не повторяются): у двоих в одной точке
            // сторона разъезда зависит от номера, так задумано.
            points in prop::collection::btree_map(
                (0i32..32, 0i32..32), (any::<bool>(), any::<bool>(), any::<bool>()), 1..16,
            ),
        ) {
            let members: Vec<_> = points.into_iter().collect();
            let build = |order: &[usize]| {
                let mut world = flat_world();
                let mut ids = vec![None; members.len()];
                for &number in order {
                    let ((x, y), (moves, is_vehicle, is_second)) = members[number];
                    let kind = if is_vehicle { UnitKind::Vehicle } else { UnitKind::Infantry };
                    let side = if is_second { Side::Second } else { Side::First };
                    let at = quarters(80 + x, 80 + y);
                    ids[number] = Some(if moves {
                        spawn_moving(&mut world, at, kind, side)
                    } else {
                        world.create_unit(at, kind, side)
                    });
                }
                collide(&mut world);
                let mut positions = Vec::new();
                for id in ids {
                    positions.push(position(&world, id.expect("номер каждого юнита записан")));
                }
                positions
            };
            let forward: Vec<usize> = (0..members.len()).collect();
            let backward: Vec<usize> = (0..members.len()).rev().collect();
            prop_assert_eq!(build(&forward), build(&backward));
        }
    }
}
