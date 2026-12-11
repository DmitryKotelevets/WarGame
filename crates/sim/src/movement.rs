//! Движение юнитов к цели.
//!
//! Юнит, у которого есть цель (`Unit::move_target`), каждый тик делает
//! шаг к ней по прямой с постоянной скоростью. Поиска пути, столкновений
//! и поворота пока нет: они появятся в вехах 4 и 6.
//!
//! Два решения, которые важны для детерминизма и для реплеев:
//! - Направление считается заново каждый тик от текущей позиции. Ошибка
//!   округления одного шага не накапливается: следующий шаг снова
//!   нацелен точно в цель.
//! - Когда до цели остаётся не больше одного шага, юнит не «доезжает
//!   остаток», а встаёт ровно в цель. Позиция после прибытия совпадает
//!   с целью бит в бит, и юнит не дрожит вокруг точки.

use crate::fixed::Fixed;
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Сколько единиц мира юнит проезжает за один тик. Пока одна скорость
/// на всех: 1/4 за тик это 7,5 единицы в секунду.
///
/// Это функция, а не константа: `Fixed::from_ratio` нельзя вызвать
/// при объявлении `const`.
pub fn unit_speed_per_tick() -> Fixed {
    Fixed::from_ratio(1, 4)
}

/// Система: двигает к цели каждый юнит, у которого она есть.
/// В `World::step()` идёт сразу после команд.
pub fn move_units(world: &mut World) {
    let speed = unit_speed_per_tick();

    for unit in world.units.iter_mut() {
        let target = match unit.move_target {
            Some(target) => target,
            // Приказа нет: юнит стоит.
            None => continue,
        };

        let to_target = target - unit.position;
        let distance = to_target.length();

        // До цели не больше одного шага: встаём точно в неё. Сюда же
        // попадает цель, равная текущей позиции (расстояние 0), поэтому
        // ниже деления на ноль быть не может.
        if distance <= speed {
            unit.position = target;
            unit.move_target = None;
            continue;
        }

        // Шаг это вектор к цели, укороченный до длины `speed`:
        // `to_target * speed / distance`. Сначала умножение, потом
        // деление: так теряется меньше точности. Оба действия округляют
        // к нулю, поэтому шаг не длиннее `speed` и перелететь цель нельзя.
        let step = Vec2Fixed::new(
            to_target.x * speed / distance,
            to_target.y * speed / distance,
        );
        unit.position = unit.position + step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::Map;
    use crate::unit::{Unit, UnitId};
    use proptest::prelude::*;

    /// Приказывает юниту идти в точку; приказ сработает в ближайшем шаге.
    fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
    }

    /// Копия юнита: чтобы сравнивать его состояние до и после шага.
    fn unit(world: &World, id: UnitId) -> Unit {
        *world.units.get(id).expect("юнит никто не удалял")
    }

    /// Расстояние от юнита до точки.
    fn distance_to(world: &World, id: UnitId, point: Vec2Fixed) -> Fixed {
        (point - unit(world, id).position).length()
    }

    #[test]
    fn unit_without_target_stays() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        let before = unit(&world, id);

        for _ in 0..10 {
            world.step();
        }

        assert_eq!(unit(&world, id), before);
    }

    #[test]
    fn unit_moves_along_the_axis_and_stops_at_the_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let target = Vec2Fixed::from_ints(10, 0);
        order_move(&mut world, id, target);

        // Первый шаг делается в том же тике, в котором применена команда.
        world.step();
        let quarter = Fixed::from_ratio(1, 4);
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(quarter, Fixed::ZERO)
        );

        // 10 единиц по 1/4 за тик это 40 шагов. После 39 юнит в одном
        // шаге от цели и ещё едет.
        for _ in 1..39 {
            world.step();
        }
        let almost = Vec2Fixed::new(Fixed::from_ratio(39, 4), Fixed::ZERO);
        assert_eq!(unit(&world, id).position, almost);
        assert_eq!(unit(&world, id).move_target, Some(target));

        // Сороковой шаг: юнит точно в цели, цель сброшена.
        world.step();
        assert_eq!(unit(&world, id).position, target);
        assert_eq!(unit(&world, id).move_target, None);
    }

    #[test]
    fn unit_stays_at_the_target_after_arrival() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(1, 0));
        for _ in 0..4 {
            world.step();
        }
        let arrived = unit(&world, id);
        assert_eq!(arrived.position, Vec2Fixed::from_ints(1, 0));
        assert_eq!(arrived.move_target, None);

        for _ in 0..10 {
            world.step();
            assert_eq!(unit(&world, id), arrived);
        }
    }

    #[test]
    fn unit_moves_diagonally_straight_to_the_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        // Треугольник 3-4-5: до цели ровно 50 единиц, это 200 шагов.
        let target = Vec2Fixed::from_ints(30, 40);
        order_move(&mut world, id, target);

        let speed = unit_speed_per_tick();
        let mut steps = 0;
        loop {
            let position_before = unit(&world, id).position;
            let distance_before = distance_to(&world, id, target);

            world.step();
            steps += 1;

            // Шаг не длиннее скорости, и каждый шаг приближает к цели.
            let step_length = (unit(&world, id).position - position_before).length();
            assert!(step_length <= speed);
            assert!(distance_to(&world, id, target) < distance_before);
            assert!(steps <= 201, "юнит не доехал за 201 шаг");

            // Цель сброшена: юнит приехал.
            if unit(&world, id).move_target.is_none() {
                break;
            }
        }

        // Шаги из-за округления чуть короче скорости, поэтому на дорогу
        // может уйти один лишний тик.
        assert!(steps == 200 || steps == 201, "шагов: {steps}");
        assert_eq!(unit(&world, id).position, target);
    }

    #[test]
    fn movement_is_symmetric_for_opposite_directions() {
        // Округление к нулю не должно делать движение «влево вниз»
        // иным, чем «вправо вверх».
        let mut positive = World::new(0, Map::new(8, 8));
        let positive_id = positive.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut positive, positive_id, Vec2Fixed::from_ints(10, 10));

        let mut negative = World::new(0, Map::new(8, 8));
        let negative_id = negative.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut negative, negative_id, Vec2Fixed::from_ints(-10, -10));

        for _ in 0..100 {
            positive.step();
            negative.step();
            assert_eq!(
                unit(&negative, negative_id).position,
                -unit(&positive, positive_id).position
            );
        }

        assert_eq!(
            unit(&negative, negative_id).position,
            Vec2Fixed::from_ints(-10, -10)
        );
        assert_eq!(unit(&negative, negative_id).move_target, None);
    }

    #[test]
    fn target_closer_than_one_step_is_reached_in_one_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let target = Vec2Fixed::new(Fixed::from_ratio(1, 10), Fixed::ZERO);
        order_move(&mut world, id, target);

        world.step();

        assert_eq!(unit(&world, id).position, target);
        assert_eq!(unit(&world, id).move_target, None);
    }

    #[test]
    fn target_equal_to_position_is_reached_in_one_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let start = Vec2Fixed::from_ints(3, 4);
        let id = world.units.spawn(start);
        order_move(&mut world, id, start);

        world.step();

        assert_eq!(unit(&world, id).position, start);
        assert_eq!(unit(&world, id).move_target, None);
    }

    #[test]
    fn new_command_on_the_way_turns_the_unit() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(10, 0));
        for _ in 0..4 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, Vec2Fixed::from_ints(1, 0));

        // Новая цель прямо «вверх» от текущей позиции: первый же шаг
        // идёт к ней, по X юнит больше не движется.
        let new_target = Vec2Fixed::from_ints(1, 5);
        order_move(&mut world, id, new_target);
        world.step();
        assert_eq!(
            unit(&world, id).position,
            Vec2Fixed::new(Fixed::ONE, Fixed::from_ratio(1, 4))
        );

        for _ in 1..20 {
            world.step();
        }
        assert_eq!(unit(&world, id).position, new_target);
        assert_eq!(unit(&world, id).move_target, None);
    }

    #[test]
    fn units_move_independently() {
        let mut world = World::new(0, Map::new(8, 8));
        let right = world.units.spawn(Vec2Fixed::ZERO);
        let down = world.units.spawn(Vec2Fixed::from_ints(0, 5));
        let idle = world.units.spawn(Vec2Fixed::from_ints(7, 7));
        order_move(&mut world, right, Vec2Fixed::from_ints(10, 0));
        order_move(&mut world, down, Vec2Fixed::from_ints(0, -5));

        world.step();
        let quarter = Fixed::from_ratio(1, 4);
        assert_eq!(
            unit(&world, right).position,
            Vec2Fixed::new(quarter, Fixed::ZERO)
        );
        assert_eq!(
            unit(&world, down).position,
            Vec2Fixed::new(Fixed::ZERO, Fixed::from_ratio(19, 4))
        );
        assert_eq!(unit(&world, idle).position, Vec2Fixed::from_ints(7, 7));

        // Обоим до цели 10 единиц: приезжают одновременно.
        for _ in 1..40 {
            world.step();
        }
        assert_eq!(unit(&world, right).position, Vec2Fixed::from_ints(10, 0));
        assert_eq!(unit(&world, down).position, Vec2Fixed::from_ints(0, -5));
        assert_eq!(unit(&world, idle).position, Vec2Fixed::from_ints(7, 7));
    }

    #[test]
    fn marked_unit_with_a_target_does_not_break_the_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        order_move(&mut world, id, Vec2Fixed::from_ints(10, 0));
        world.units.mark_for_removal(id);

        world.step();

        assert_eq!(world.units.get(id), None);
    }

    proptest! {
        /// Из любой точки в любую юнит приезжает точно в цель, по пути
        /// не удаляется от неё и не тратит заметно больше времени, чем
        /// расстояние, делённое на скорость.
        #[test]
        fn unit_always_arrives_exactly(
            start_x in -1000i32..1000,
            start_y in -1000i32..1000,
            target_x in -1000i32..1000,
            target_y in -1000i32..1000,
        ) {
            let mut world = World::new(0, Map::new(8, 8));
            let id = world.units.spawn(Vec2Fixed::from_ints(start_x, start_y));
            let target = Vec2Fixed::from_ints(target_x, target_y);
            order_move(&mut world, id, target);

            // Два тика запаса: один на неполный последний шаг, один
            // на шаги, укороченные округлением.
            let distance = distance_to(&world, id, target);
            let max_steps = (distance / unit_speed_per_tick()).floor_to_int() + 2;

            let mut previous_distance = distance;
            for _ in 0..max_steps {
                world.step();
                let current_distance = distance_to(&world, id, target);
                prop_assert!(current_distance <= previous_distance);
                previous_distance = current_distance;
            }

            prop_assert_eq!(unit(&world, id).position, target);
            prop_assert_eq!(unit(&world, id).move_target, None);
        }
    }
}
