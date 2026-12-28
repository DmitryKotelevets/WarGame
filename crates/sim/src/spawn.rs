//! Создание юнита командой `Command::SpawnUnit`.
//!
//! Юнит появляется в мире только так: через очередь команд, на своём
//! тике. Поэтому создание попадает в реплей и одинаково у всех, кто
//! прогоняет те же команды. Исключение одно: юниты из строк `unit`
//! сценария создаются до первого тика напрямую (`scenario::run`).
//!
//! Правила:
//!
//! - Точка вне карты или в непроходимой клетке: команда пропускается.
//!   Это не ошибка, как и приказ погибшему юниту: команда может прийти
//!   из консоли, реплея или сети, и ронять мир из-за неё нельзя.
//! - Точка, занятая другим юнитом, разрешена. Наложение в том же тике
//!   начинает разводить `collision::resolve_collisions`.
//! - Новый юнит стоит: курс (1, 0), скорость 0, пути нет, здоровье полное.

use crate::unit::{Side, UnitKind};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Применяет команду «создать юнит». Вызывается из `apply_commands`.
pub fn spawn_unit(world: &mut World, kind: UnitKind, side: Side, position: Vec2Fixed) {
    let cell = match world.map.cell_at(position) {
        Some(cell) => cell,
        // Точка вне карты: команда пропускается.
        None => return,
    };
    if !world.map.is_passable(cell) {
        // Точка в стене: команда пропускается.
        return;
    }
    // Идентификатор нового юнита здесь не нужен: кто поставил команду,
    // найдёт юнит в мире после тика.
    world.create_unit(position, kind, side);
}

#[cfg(test)]
mod tests {
    use crate::command::Command;
    use crate::fixed::Fixed;
    use crate::game_data::GameData;
    use crate::map::{CellCoord, Map};
    use crate::tick::Tick;
    use crate::unit::{Side, Unit, UnitId, UnitKind};
    use crate::vec2::Vec2Fixed;
    use crate::world::World;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Ставит команду создания на тик `tick`.
    fn order_spawn(world: &mut World, tick: u32, kind: UnitKind, position: Vec2Fixed) {
        world.schedule_command(
            Tick::from_raw(tick),
            Command::SpawnUnit {
                kind,
                side: Side::First,
                position,
            },
        );
    }

    /// Все юниты мира по порядку номеров.
    fn units(world: &World) -> Vec<Unit> {
        world.units.iter().cloned().collect()
    }

    /// Мир на ровной карте 16 на 16 клеток (32 на 32 единицы).
    fn flat_world() -> World {
        World::new(7, Map::new(16, 16))
    }

    #[test]
    fn unit_gets_the_side_of_the_command_and_full_health_from_the_world_data() {
        // Числа не образцовые: видно, что здоровье взято из мира.
        let mut data = GameData::reference();
        data.infantry.max_health = 7;
        data.vehicle.max_health = 70;
        // Без оружия: иначе враги ранят друг друга в первом же тике.
        data.infantry.weapon = None;
        data.vehicle.weapon = None;
        let mut world = World::with_data(7, Map::new(16, 16), data);
        for (kind, side, x) in [
            (UnitKind::Infantry, Side::First, 4),
            (UnitKind::Vehicle, Side::Second, 12),
        ] {
            world.schedule_command(
                Tick::ZERO,
                Command::SpawnUnit {
                    kind,
                    side,
                    position: point(x, 4),
                },
            );
        }
        world.step();

        let units = units(&world);
        assert_eq!((units[0].side, units[0].health), (Side::First, 7));
        assert_eq!((units[1].side, units[1].health), (Side::Second, 70));
    }

    #[test]
    fn queued_side_is_in_the_hash() {
        let mut hashes = Vec::new();
        for side in [Side::First, Side::Second] {
            let mut world = flat_world();
            world.schedule_command(
                Tick::from_raw(5),
                Command::SpawnUnit {
                    kind: UnitKind::Infantry,
                    side,
                    position: point(4, 4),
                },
            );
            hashes.push(world.hash());
        }
        assert_ne!(hashes[0], hashes[1]);
    }

    #[test]
    fn unit_appears_on_the_tick_of_the_command() {
        let mut world = flat_world();
        order_spawn(&mut world, 2, UnitKind::Vehicle, point(10, 12));

        // Шаги тиков 0 и 1: команде ещё рано.
        world.step();
        world.step();
        assert_eq!(world.units.len(), 0);

        // Шаг тика 2 применяет команду.
        world.step();
        let units = units(&world);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].kind, UnitKind::Vehicle);
        assert_eq!(units[0].position, point(10, 12));
        assert_eq!(units[0].heading, point(1, 0));
        assert_eq!(units[0].speed, Fixed::ZERO);
        assert_eq!(units[0].destination(), None);
        assert!(world.commands.is_empty());
    }

    #[test]
    fn kind_of_the_unit_is_the_kind_in_the_command() {
        let mut world = flat_world();
        order_spawn(&mut world, 0, UnitKind::Infantry, point(5, 5));
        order_spawn(&mut world, 0, UnitKind::Vehicle, point(15, 5));
        world.step();

        let units = units(&world);
        assert_eq!(units.len(), 2);
        // Номера в порядке постановки команд.
        assert_eq!(units[0].id.index, 0);
        assert_eq!(units[0].kind, UnitKind::Infantry);
        assert_eq!(units[0].position, point(5, 5));
        assert_eq!(units[1].id.index, 1);
        assert_eq!(units[1].kind, UnitKind::Vehicle);
        assert_eq!(units[1].position, point(15, 5));
    }

    #[test]
    fn spawn_and_move_commands_of_one_tick_are_both_applied() {
        let mut world = flat_world();
        let walker = world.units.spawn(point(5, 5));
        world.schedule_command(
            Tick::ZERO,
            Command::MoveTo {
                unit: walker,
                target: point(5, 25),
            },
        );
        order_spawn(&mut world, 0, UnitKind::Infantry, point(20, 20));

        for _ in 0..5 {
            world.step();
        }
        assert_eq!(world.units.len(), 2);
        let walker_now = world.units.get(walker).expect("юнит на месте");
        assert_ne!(walker_now.position, point(5, 5), "юнит поехал");
    }

    #[test]
    fn point_in_a_wall_or_off_the_map_is_skipped() {
        let mut map = Map::new(16, 16);
        // Клетка (5, 5) это точки от 10 до 12 по обеим осям.
        map.set_passable(CellCoord { x: 5, y: 5 }, false);
        let mut world = World::new(7, map);
        order_spawn(&mut world, 0, UnitKind::Infantry, point(11, 11));
        order_spawn(&mut world, 0, UnitKind::Vehicle, point(-3, 4));
        order_spawn(&mut world, 0, UnitKind::Vehicle, point(40, 4));
        // Хорошая команда после плохих применяется.
        order_spawn(&mut world, 0, UnitKind::Vehicle, point(4, 4));

        // `step()` в отладочной сборке сам проверяет инварианты мира.
        world.step();
        let units = units(&world);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].position, point(4, 4));
        assert!(world.commands.is_empty());

        world.step();
        assert_eq!(world.units.len(), 1);
    }

    #[test]
    fn ten_units_spawned_in_one_point_spread_out() {
        let mut world = flat_world();
        for _ in 0..10 {
            order_spawn(&mut world, 0, UnitKind::Infantry, point(16, 16));
        }

        for _ in 0..200 {
            world.step();
        }

        let units = units(&world);
        assert_eq!(units.len(), 10);
        for first in 0..units.len() {
            for second in (first + 1)..units.len() {
                let gap = (units[first].position - units[second].position).length();
                assert!(
                    gap >= units[first].radius + units[second].radius,
                    "юниты {first} и {second} наложены: расстояние {gap:?}"
                );
            }
        }
    }

    #[test]
    fn spawned_unit_takes_orders() {
        let mut world = flat_world();
        order_spawn(&mut world, 0, UnitKind::Vehicle, point(5, 5));
        world.step();
        let id = units(&world)[0].id;
        assert_eq!(
            id,
            UnitId {
                index: 0,
                generation: 0
            }
        );

        world.schedule_command(
            world.tick,
            Command::MoveTo {
                unit: id,
                target: point(25, 20),
            },
        );
        for _ in 0..300 {
            world.step();
        }
        let unit = world.units.get(id).expect("юнит на месте");
        assert_eq!(unit.position, point(25, 20));
        assert_eq!(unit.destination(), None);
    }

    /// Хеш мира с одной командой создания в очереди.
    fn hash_with(tick: u32, kind: UnitKind, position: Vec2Fixed) -> crate::hash::WorldHash {
        let mut world = flat_world();
        order_spawn(&mut world, tick, kind, position);
        world.hash()
    }

    #[test]
    fn queued_spawn_command_is_in_the_hash() {
        let base = hash_with(3, UnitKind::Infantry, point(5, 5));
        assert_eq!(base, hash_with(3, UnitKind::Infantry, point(5, 5)));
        assert_ne!(base, flat_world().hash());
        assert_ne!(base, hash_with(3, UnitKind::Vehicle, point(5, 5)));
        assert_ne!(base, hash_with(3, UnitKind::Infantry, point(5, 6)));
        assert_ne!(base, hash_with(4, UnitKind::Infantry, point(5, 5)));

        // Команда «иди в точку» с теми же числами это другой хеш.
        let mut world = flat_world();
        world.schedule_command(
            Tick::from_raw(3),
            Command::MoveTo {
                unit: UnitId {
                    index: 0,
                    generation: 0,
                },
                target: point(5, 5),
            },
        );
        assert_ne!(base, world.hash());
    }

    #[test]
    fn two_runs_with_spawn_commands_give_the_same_hashes() {
        let build = || {
            let mut world = flat_world();
            order_spawn(&mut world, 0, UnitKind::Vehicle, point(8, 8));
            order_spawn(&mut world, 3, UnitKind::Infantry, point(8, 8));
            order_spawn(&mut world, 3, UnitKind::Infantry, point(9, 8));
            order_spawn(&mut world, 10, UnitKind::Vehicle, point(20, 20));
            world
        };
        let mut first = build();
        let mut second = build();
        for _ in 0..60 {
            first.step();
            second.step();
            assert_eq!(first.hash(), second.hash());
        }
        assert_eq!(first.units.len(), 4);
    }
}
