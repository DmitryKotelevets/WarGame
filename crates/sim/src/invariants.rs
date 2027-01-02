//! Проверка инвариантов мира.
//!
//! Инвариант это правило, которое верно для любого исправного мира после
//! любого шага: например, «юнит лежит в ячейке со своим номером». Если
//! система нарушила такое правило, мир испорчен, но заметно это станет
//! не сразу: через тысячу тиков юнит поведёт себя странно или разойдётся
//! хеш. Поэтому в отладочной сборке `World::step()` заканчивается этой
//! проверкой, и нарушение даёт панику с названием правила в том же тике.
//!
//! Сами правила записаны рядом с данными, которые они проверяют, потому
//! что поля хранилища и очереди закрыты:
//! - `UnitStore::check_invariants`: юниты и ячейки;
//! - `CommandQueue::check_invariants`: очередь команд;
//! - `Map::check_invariants`: карта;
//! - `PathQueue::check_invariants`: очередь запросов пути;
//! - `GameData::check`: параметры юнитов и оружия.
//!
//! Здесь единая точка входа и место для будущих правил, которые связывают
//! разные части мира (цель атаки существует, юнит внутри карты).
//!
//! Проверка мир только читает, поэтому на хеш и детерминизм не влияет.

use crate::unit::{AttackReason, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Проверяет все инварианты мира. Нарушение это паника.
///
/// Правила сформулированы для мира после шага. Между шагами одно из них
/// законно нарушается: отметки на удаление ставятся снаружи и живут
/// до конца ближайшего шага.
///
/// Функция открыта и собирается в любой сборке: её вызывают тесты
/// и смогут вызывать инструменты из `tools`.
pub fn check_invariants(world: &World) {
    // Разбор на поля целиком: новое поле мира без строки здесь
    // не скомпилируется (то же в `World::hash`).
    let World {
        tick,
        units,
        // Проверять нечего: любое состояние генератора допустимо.
        rng: _,
        commands,
        map,
        path_queue,
        // Счётчик номеров: сам по себе он верен любой.
        next_group_order: _,
        game_data,
        shells,
        wrecks,
        // Правил нет: события никто в симуляции не читает.
        events: _,
    } = world;

    // У самого `tick` правил тоже нет (любой номер допустим), но он
    // нужен очереди: она сама не знает, какой тик сейчас.
    units.check_invariants(game_data);
    commands.check_invariants(*tick);
    map.check_invariants();
    path_queue.check_invariants(map);
    // Файл параметров проверяет разбор, но команду `SetGameData` может
    // поставить любой код: с нулевым весом или скоростью мир сломан.
    if let Err(message) = game_data.check() {
        panic!("invariant violated: bad game data: {message}");
    }

    // Долетевший снаряд убирается в тот же тик. Неподвижный прямой ни в кого
    // не попал бы, а навесной взорвётся под собой.
    for shell in shells {
        let is_stuck = shell.step == Vec2Fixed::ZERO && shell.lob.is_none();
        if shell.ticks_left == 0 || is_stuck {
            panic!("invariant violated: dead shell in the world: {shell:?}");
        }
    }

    // Остов это непроходимая клетка, двух остовов в клетке не бывает,
    // и тот, у кого вышел срок, уже убран.
    for (index, wreck) in wrecks.iter().enumerate() {
        if map.is_passable(wreck.cell) {
            panic!("invariant violated: passable cell under a wreck: {wreck:?}");
        }
        if wreck.disappears_at < *tick {
            panic!("invariant violated: overdue wreck at {tick:?}: {wreck:?}");
        }
        for later in &wrecks[index + 1..] {
            if later.cell == wreck.cell {
                panic!("invariant violated: two wrecks in one cell: {wreck:?}");
            }
        }
    }

    // Правило, которое связывает очередь и юниты: пока юнит ждёт путь,
    // он стоит. Приказ очищает путь, а новый путь записывается только
    // вместе с удалением запроса. Запрос погибшего юнита законен:
    // очередь выбросит его, когда до него дойдёт.
    for id in path_queue.waiting_units() {
        // Два условия в одном `if`: юнит жив и путь у него не пуст.
        if let Some(unit) = units.get(id)
            && !unit.path.is_empty()
        {
            panic!("World: unit {id:?} waits for a path but already has one");
        }
    }

    // Состояние и путь согласованы: стоящий никуда не едет, а едущий без
    // пути ждёт его в очереди. Иначе юнит «едет» и не сдвинется никогда.
    let waiting = path_queue.waiting_units();
    for unit in units.iter() {
        match unit.state {
            UnitState::Standing { .. } => {
                if !unit.path.is_empty() {
                    panic!("invariant violated: standing unit {:?} has a path", unit.id);
                }
            }
            UnitState::Moving
            | UnitState::AttackMoving
            | UnitState::Returning { .. }
            | UnitState::TakingCover { .. } => {
                if unit.path.is_empty() && !waiting.contains(&unit.id) {
                    panic!(
                        "invariant violated: unit {:?} is on its way without a path or a request",
                        unit.id
                    );
                }
            }
            // По приказу юнит стоит на дальности или едет к цели: верно
            // и то, и другое. Стоявший без приказа тоже подъезжает
            // к врагу сам (`pursuit.rs`). А кто шёл с атакой, тот встал
            // и врага не догоняет.
            UnitState::Attacking { reason, .. } => match reason {
                AttackReason::Ordered | AttackReason::OnGuard { .. } => {}
                AttackReason::OnTheMove { .. } => {
                    if !unit.path.is_empty() {
                        panic!(
                            "invariant violated: unit {:?} fights from its place but has a path",
                            unit.id
                        );
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::Map;
    use crate::tick::Tick;

    #[test]
    #[should_panic(expected = "has a path")]
    fn standing_unit_with_a_path_breaks_the_invariants() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(1, 2));
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.path = vec![Vec2Fixed::from_ints(5, 5)];
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "fights from its place but has a path")]
    fn fighter_on_the_move_with_a_path_breaks_the_invariants() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(1, 2));
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.path = vec![Vec2Fixed::from_ints(5, 5)];
        unit.state = UnitState::Attacking {
            target: id,
            reason: AttackReason::OnTheMove {
                goal: Vec2Fixed::from_ints(1, 2),
            },
        };
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "without a path or a request")]
    fn moving_unit_without_a_path_or_a_request_breaks_the_invariants() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(1, 2));
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.state = UnitState::Moving;
        check_invariants(&world);
    }

    #[test]
    fn empty_world_passes() {
        let world = World::new(0, Map::new(8, 8));
        check_invariants(&world);
    }

    #[test]
    fn world_with_the_example_map_passes() {
        let text = include_str!("../../../maps/example.txt");
        let map = match crate::map_text::parse_map(text) {
            Ok(map) => map,
            Err(message) => panic!("карта-образец должна разобраться: {message}"),
        };
        let mut world = World::new(0, map);
        check_invariants(&world);
        world.step();
        check_invariants(&world);
    }

    #[test]
    fn world_with_units_and_a_reused_slot_passes() {
        let mut world = World::new(0, Map::new(8, 8));
        let dies = world.units.spawn(Vec2Fixed::from_ints(1, 2));
        world.units.spawn(Vec2Fixed::from_ints(3, 4));
        check_invariants(&world);

        world.units.mark_for_removal(dies);
        world.step();
        check_invariants(&world);

        // Новый юнит занял ячейку погибшего.
        let heir = world.units.spawn(Vec2Fixed::ZERO);
        assert_eq!(heir.index, dies.index);
        check_invariants(&world);
    }

    #[test]
    fn world_with_queued_commands_passes() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.step();
        // Одна команда на текущий тик, одна на далёкий.
        let command = Command::MoveTo {
            unit: id,
            target: Vec2Fixed::from_ints(5, 5),
        };
        // `clone`: команда уходит в очередь целиком, а нужна дважды.
        world.schedule_command(world.tick, command.clone());
        world.schedule_command(Tick::from_raw(50), command);
        check_invariants(&world);
    }

    #[test]
    fn world_passes_after_a_hundred_steps_of_movement() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.schedule_command(
            Tick::from_raw(2),
            Command::MoveTo {
                unit: id,
                target: Vec2Fixed::from_ints(10, -20),
            },
        );
        for _ in 0..100 {
            world.step();
        }
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "invariant violated: unit id index differs from its slot index")]
    fn check_reaches_the_unit_store() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.id.index = 7;
        check_invariants(&world);
    }

    #[test]
    #[should_panic(expected = "invariant violated: unit radius is not positive")]
    fn unit_with_zero_radius_fails_the_check() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.radius = crate::fixed::Fixed::ZERO;
        check_invariants(&world);
    }

    /// Проверяет мир с одним пехотинцем, у которого здоровье `health`.
    fn check_infantry_with_health(health: u32) {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.units.get_mut(id).expect("юнит создан").health = health;
        check_invariants(&world);
    }

    #[test]
    fn health_from_one_to_the_maximum_passes() {
        check_infantry_with_health(1);
        check_infantry_with_health(40);
    }

    #[test]
    #[should_panic(expected = "invariant violated: unit health is out of range")]
    fn unit_with_zero_health_fails_the_check() {
        check_infantry_with_health(0);
    }

    #[test]
    #[should_panic(expected = "invariant violated: unit health is out of range")]
    fn unit_healthier_than_its_kind_fails_the_check() {
        check_infantry_with_health(41);
    }

    #[test]
    #[should_panic(expected = "invariant violated: command for a past tick is still queued")]
    fn check_passes_the_world_tick_to_the_queue() {
        let mut world = World::new(0, Map::new(8, 8));
        world.step();
        world.step();
        // `World::schedule_command` такую команду не пустит, поэтому
        // тест ставит её прямо в очередь: тик 1 при тике мира 2.
        let command = Command::MoveTo {
            unit: crate::unit::UnitId {
                index: 0,
                generation: 0,
            },
            target: Vec2Fixed::ZERO,
        };
        world.commands.schedule(Tick::from_raw(1), command);
        check_invariants(&world);
    }

    // Только в отладочной сборке: при `cargo test --release` проверки
    // в `step()` нет, и ждать от него паники нельзя.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "invariant violated: unit radius is not positive")]
    fn step_runs_the_check_in_debug_builds() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        // Портится радиус, а не идентификатор: с чужим номером ячейки
        // шаг упал бы раньше, в столкновениях, и до проверки не дошёл бы.
        unit.radius = crate::fixed::Fixed::ZERO;
        world.step();
    }

    #[test]
    fn check_does_not_change_the_world() {
        let mut world = World::new(9, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::from_ints(1, 2));
        world.schedule_command(
            Tick::from_raw(3),
            Command::MoveTo {
                unit: id,
                target: Vec2Fixed::from_ints(4, 5),
            },
        );
        world.step();

        let before = world.hash();
        check_invariants(&world);
        assert_eq!(world.hash(), before);
    }
}
