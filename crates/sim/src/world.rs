//! Мир симуляции.
//!
//! `World` владеет всем состоянием игры. Если два мира равны поле в поле,
//! их будущее одинаково: на этом держатся реплеи и будущая сетевая игра.
//! Поэтому никакого состояния симуляции вне `World` быть не должно
//! (ни глобальных переменных, ни значений, спрятанных в системах).
//!
//! Поля открыты. Системы это обычные функции, которым нужны сразу
//! несколько полей мира, а клиент получает мир только по неизменяемой
//! ссылке `&World` и испортить его не может.
//!
//! Продвигает мир `World::step()` из `step.rs`.

use crate::command::{Command, CommandQueue};
use crate::event::WorldEvent;
use crate::game_data::GameData;
use crate::hash::{StateHasher, WorldHash};
use crate::map::Map;
use crate::path_queue::PathQueue;
use crate::rng::Rng;
use crate::shell::{Shell, hash_shells};
use crate::tick::Tick;
use crate::unit::{Side, UnitId, UnitKind};
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;
use crate::wreck::{Wreck, hash_wrecks};

/// Всё состояние симуляции.
pub struct World {
    /// Сколько шагов уже выполнено. Во время шага это номер тика,
    /// который сейчас считается.
    pub tick: Tick,
    /// Все юниты.
    pub units: UnitStore,
    /// Единственный источник случайности в игре.
    pub rng: Rng,
    /// Команды, ждущие своего тика. Ставятся через `schedule_command`.
    pub commands: CommandQueue,
    /// Карта: сетка клеток с проходимостью и высотой. Задаётся при
    /// создании мира. По ней считаются пути юнитов.
    pub map: Map,
    /// Запросы пути, ждущие обслуживания. Ставят их команды `MoveTo`
    /// и `MoveGroup`, обслуживает система `process_path_requests`.
    pub path_queue: PathQueue,
    /// Номер, который получит следующий групповой приказ
    /// (`Unit::group_order`). Растёт на единицу с каждым приказом группе
    /// хотя бы из двух юнитов, номера не повторяются.
    pub next_group_order: u32,
    /// Параметры юнитов и оружия. Задаются при создании мира, дальше
    /// меняются только командой `SetGameData`: от них зависит будущее,
    /// и замена мимо команд сделала бы прогон неповторимым.
    pub game_data: GameData,
    /// Снаряды в полёте, в порядке выстрелов (`shell.rs`).
    pub shells: Vec<Shell>,
    /// Остовы подбитой техники, в порядке гибели (`wreck.rs`). Клетка
    /// каждого непроходима в `map`.
    pub wrecks: Vec<Wreck>,
    /// Что случилось за последний тик (`event.rs`). Это выход симуляции:
    /// системы его только пополняют, и в хеш он не входит.
    pub events: Vec<WorldEvent>,
}

impl World {
    /// Мир в начале игры: тик 0, юнитов нет. Сид задаёт всю будущую
    /// случайность: два мира с одним сидом, одной картой и одними
    /// командами проживут одинаковую жизнь.
    ///
    /// Карта передаётся сюда и дальше принадлежит миру: мира без карты
    /// не бывает, и запасной карты по умолчанию нет.
    ///
    /// Параметры юнитов здесь образцовые, из кода (`GameData::reference`):
    /// на них идут тесты, замеры и сценарии. Игра берёт параметры из файла
    /// и строит мир через `with_data`.
    pub fn new(seed: u64, map: Map) -> World {
        World::with_data(seed, map, GameData::reference())
    }

    /// То же, но с заданными параметрами юнитов и оружия.
    pub fn with_data(seed: u64, map: Map, game_data: GameData) -> World {
        World {
            tick: Tick::ZERO,
            units: UnitStore::new(),
            rng: Rng::new(seed),
            commands: CommandQueue::new(),
            map,
            path_queue: PathQueue::new(),
            next_group_order: 0,
            game_data,
            shells: Vec::new(),
            wrecks: Vec::new(),
            events: Vec::new(),
        }
    }

    /// Создаёт целого юнита: здоровье берётся из параметров этого мира.
    ///
    /// Во время игры сюда ведёт только команда `SpawnUnit`. Напрямую метод
    /// зовут до первого тика: стартовая расстановка клиента и строки
    /// `unit` сценария.
    pub fn create_unit(&mut self, position: Vec2Fixed, kind: UnitKind, side: Side) -> UnitId {
        let health = self.game_data.unit_stats(kind).max_health;
        self.units.spawn_unit(position, kind, side, health)
    }

    /// Ставит команду на тик `tick`. Это единственный вход в симуляцию
    /// для игрока, ИИ и реплея.
    ///
    /// Команда на текущий тик применится ближайшим `step()`. Команда
    /// на уже прошедший тик это паника: она никогда бы не выполнилась,
    /// а тихо сдвинуть её на «сейчас» значит получить прогон, который
    /// расходится с реплеем.
    pub fn schedule_command(&mut self, tick: Tick, command: Command) {
        if tick < self.tick {
            panic!(
                "World::schedule_command: command for a tick that has already passed \
                 (command tick {tick:?}, world tick {:?})",
                self.tick
            );
        }
        self.commands.schedule(tick, command);
    }

    /// Хеш всего состояния мира. Мир не меняет.
    ///
    /// Порядок записи: тик, генератор, юниты, очередь команд, очередь
    /// запросов пути, номер следующего группового приказа, параметры
    /// юнитов и оружия, снаряды, остовы, карта.
    /// Порядок это часть формата
    /// хеша: менять его можно только вместе с эталоном в тесте
    /// `reference_hash`.
    pub fn hash(&self) -> WorldHash {
        // Разбор на поля целиком: новое поле мира без строки в хеше
        // не скомпилируется.
        let World {
            tick,
            units,
            rng,
            commands,
            map,
            path_queue,
            next_group_order,
            game_data,
            shells,
            wrecks,
            // Не состояние, а выход: на будущее мира не влияет.
            events: _,
        } = self;

        let mut hasher = StateHasher::new();
        hasher.write_u32(tick.raw());
        hasher.write_u64(rng.state());
        units.hash_into(&mut hasher);
        commands.hash_into(&mut hasher);
        path_queue.hash_into(&mut hasher);
        hasher.write_u32(*next_group_order);
        game_data.hash_into(&mut hasher);
        hash_shells(shells, &mut hasher);
        hash_wrecks(wrecks, &mut hasher);
        map.hash_into(&mut hasher);
        hasher.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Явное имя: в `proptest::prelude` есть свой `Rng` (см. `rng.rs`).
    use crate::map::CellCoord;
    use crate::rng::Rng;
    use proptest::prelude::*;

    #[test]
    fn new_world_is_empty_at_tick_zero() {
        let world = World::new(0, Map::new(8, 8));
        assert_eq!(world.tick, Tick::ZERO);
        assert!(world.units.is_empty());
    }

    #[test]
    fn new_world_seeds_its_rng() {
        let world = World::new(777, Map::new(8, 8));
        assert_eq!(world.rng, Rng::new(777));
        // Другой сид это другой мир.
        assert_ne!(World::new(778, Map::new(8, 8)).rng, world.rng);
    }

    #[test]
    fn new_world_owns_the_given_map() {
        let mut map = Map::new(5, 4);
        map.set_passable(CellCoord { x: 2, y: 3 }, false);
        map.set_elevation(CellCoord { x: 0, y: 1 }, crate::fixed::Fixed::ONE);

        // `clone()` здесь нужен тесту: карта уходит в мир насовсем,
        // а сравнить её надо с тем, что было до этого.
        let world = World::new(0, map.clone());
        assert_eq!(world.map, map);
    }

    #[test]
    fn hash_depends_on_the_map() {
        let flat = World::new(0, Map::new(8, 8));

        // Другой размер.
        assert_ne!(World::new(0, Map::new(8, 9)).hash(), flat.hash());

        // Одна непроходимая клетка.
        let mut wall = Map::new(8, 8);
        wall.set_passable(CellCoord { x: 3, y: 4 }, false);
        let wall = World::new(0, wall);
        assert_ne!(wall.hash(), flat.hash());

        // Та же клетка в другом месте.
        let mut other_wall = Map::new(8, 8);
        other_wall.set_passable(CellCoord { x: 4, y: 3 }, false);
        assert_ne!(World::new(0, other_wall).hash(), wall.hash());

        // Высота одной клетки, на самый маленький шаг сетки.
        let mut bump = Map::new(8, 8);
        bump.set_elevation(CellCoord { x: 3, y: 4 }, crate::fixed::Fixed::from_raw(1));
        assert_ne!(World::new(0, bump).hash(), flat.hash());
    }

    #[test]
    fn map_is_hashed_after_everything_else() {
        // Хеш мира это хеш прежних полей, за которыми записана карта.
        let world = sample_world();
        let mut hasher = StateHasher::new();
        hasher.write_u32(world.tick.raw());
        hasher.write_u64(world.rng.state());
        world.units.hash_into(&mut hasher);
        world.commands.hash_into(&mut hasher);
        world.path_queue.hash_into(&mut hasher);
        hasher.write_u32(world.next_group_order);
        world.game_data.hash_into(&mut hasher);
        hash_shells(&world.shells, &mut hasher);
        hash_wrecks(&world.wrecks, &mut hasher);
        world.map.hash_into(&mut hasher);
        assert_eq!(world.hash(), hasher.finish());
    }

    #[test]
    fn steps_do_not_change_the_map() {
        let mut map = Map::new(8, 8);
        map.set_passable(CellCoord { x: 1, y: 1 }, false);
        let mut world = World::new(3, map.clone());
        let id = world.units.spawn(Vec2Fixed::from_ints(1, 1));
        world.schedule_command(Tick::from_raw(2), move_to(id, 13, 9));
        for _ in 0..100 {
            world.step();
        }
        assert_eq!(world.map, map);
    }

    /// Небольшой мир для тестов хеша: сид 5, два юнита, три шага.
    fn sample_world() -> World {
        let mut world = World::new(5, Map::new(8, 8));
        world.units.spawn(Vec2Fixed::from_ints(1, 2));
        world.units.spawn(Vec2Fixed::from_ints(-3, 4));
        for _ in 0..3 {
            world.step();
        }
        world
    }

    #[test]
    fn equal_worlds_have_equal_hashes() {
        let first = sample_world();
        let second = sample_world();
        assert_eq!(first.hash(), second.hash());
        // Подсчёт хеша мир не меняет.
        assert_eq!(first.hash(), first.hash());
    }

    #[test]
    fn hash_depends_on_seed() {
        assert_ne!(
            World::new(1, Map::new(8, 8)).hash(),
            World::new(2, Map::new(8, 8)).hash()
        );
    }

    #[test]
    fn hash_depends_on_tick() {
        let mut world = sample_world();
        let before = world.hash();
        world.step();
        assert_ne!(world.hash(), before);
    }

    #[test]
    fn hash_depends_on_rng_state() {
        let mut world = sample_world();
        let before = world.hash();
        world.rng.next_u64();
        assert_ne!(world.hash(), before);
    }

    #[test]
    fn hash_depends_on_unit_count() {
        let mut world = sample_world();
        let before = world.hash();
        world.units.spawn(Vec2Fixed::ZERO);
        assert_ne!(world.hash(), before);
    }

    #[test]
    fn hash_depends_on_each_coordinate() {
        let mut first = World::new(0, Map::new(8, 8));
        first.units.spawn(Vec2Fixed::from_ints(1, 2));
        let mut second = World::new(0, Map::new(8, 8));
        second.units.spawn(Vec2Fixed::from_ints(2, 1));
        assert_ne!(first.hash(), second.hash());

        // Сдвиг на самый маленький шаг сетки тоже виден.
        let mut third = World::new(0, Map::new(8, 8));
        let id = third.units.spawn(Vec2Fixed::from_ints(1, 2));
        let unit = third.units.get_mut(id).expect("юнит только что создан");
        unit.position.x = crate::fixed::Fixed::from_raw(unit.position.x.raw() + 1);
        assert_ne!(first.hash(), third.hash());
    }

    #[test]
    fn hash_depends_on_removal_mark() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let before = world.hash();
        world.units.mark_for_removal(id);
        assert_ne!(world.hash(), before);
    }

    #[test]
    fn hash_remembers_a_unit_that_lived_and_died() {
        // В обоих мирах сейчас нет юнитов и тик равен 1, но в первом
        // ячейка 0 уже была занята: следующий юнит получит в нём
        // поколение 1, а во втором поколение 0. Это разные состояния.
        let mut first = World::new(0, Map::new(8, 8));
        let id = first.units.spawn(Vec2Fixed::ZERO);
        first.units.mark_for_removal(id);
        first.step();

        let mut second = World::new(0, Map::new(8, 8));
        second.step();

        assert!(first.units.is_empty());
        assert!(second.units.is_empty());
        assert_ne!(first.hash(), second.hash());
    }

    #[test]
    fn reference_hash() {
        // Эталон. Этот тест падает при любом изменении формата хеша или
        // логики симуляции, после которого старые реплеи перестают
        // сходиться. Число меняется только с согласия автора, обычно
        // вместе с `SIM_VERSION`.
        let mut world = World::new(2026, Map::new(8, 8));
        world.units.spawn(Vec2Fixed::from_ints(3, 4));
        let removed = world.units.spawn(Vec2Fixed::from_ints(-5, 6));
        let marked = world.units.spawn(Vec2Fixed::from_ints(7, -8));
        world.units.mark_for_removal(removed);
        for _ in 0..10 {
            world.step();
        }
        world.units.mark_for_removal(marked);

        assert_eq!(world.hash(), WorldHash::from_raw(0x4810_9d6b_e665_5cd2));
    }

    /// Команда «иди в точку» для коротких записей в тестах.
    fn move_to(unit: UnitId, x: i32, y: i32) -> Command {
        Command::MoveTo {
            unit,
            target: Vec2Fixed::from_ints(x, y),
        }
    }

    #[test]
    fn hash_depends_on_scheduled_commands() {
        let mut world = sample_world();
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let empty_queue = world.hash();

        // Команда в очереди ещё ничего не сделала, но будущее мира
        // уже другое.
        world.schedule_command(Tick::from_raw(10), move_to(id, 1, 2));
        let with_command = world.hash();
        assert_ne!(with_command, empty_queue);

        // Та же команда на другой тик.
        let mut other_tick = sample_world();
        other_tick.units.spawn(Vec2Fixed::ZERO);
        other_tick.schedule_command(Tick::from_raw(11), move_to(id, 1, 2));
        assert_ne!(other_tick.hash(), with_command);

        // Та же команда с другой целью.
        let mut other_target = sample_world();
        other_target.units.spawn(Vec2Fixed::ZERO);
        other_target.schedule_command(Tick::from_raw(10), move_to(id, 2, 1));
        assert_ne!(other_target.hash(), with_command);

        // Та же команда другому юниту.
        let mut other_unit = sample_world();
        other_unit.units.spawn(Vec2Fixed::ZERO);
        let first = UnitId {
            index: 0,
            generation: 0,
        };
        assert_ne!(first, id);
        other_unit.schedule_command(Tick::from_raw(10), move_to(first, 1, 2));
        assert_ne!(other_unit.hash(), with_command);
    }

    #[test]
    fn hash_depends_on_side_and_health() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let whole = world.hash();

        world.units.get_mut(id).expect("юнит создан").health -= 1;
        let wounded = world.hash();
        assert_ne!(wounded, whole);

        world.units.get_mut(id).expect("юнит создан").side = Side::Second;
        assert_ne!(world.hash(), wounded);
        assert_ne!(world.hash(), whole);
    }

    #[test]
    fn hash_depends_on_reload_aim_and_every_shell_field() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let mut hashes = vec![world.hash()];
        world.units.get_mut(id).expect("юнит создан").reload_left = 1;
        hashes.push(world.hash());
        // Было (1, 0): каждая правка меняет одну координату.
        for aim in [Vec2Fixed::from_ints(1, 1), Vec2Fixed::from_ints(0, 0)] {
            world.units.get_mut(id).expect("юнит создан").aim = aim;
            hashes.push(world.hash());
        }

        let shell = Shell {
            position: Vec2Fixed::from_ints(1, 2),
            step: Vec2Fixed::from_ints(3, 4),
            side: Side::First,
            ticks_left: 5,
            damage: 6,
            penetration: 8,
            shooter: id,
            lob: None,
        };
        let some_lob = |blast_radius, flight_ticks| {
            Some(crate::lobbed::Lob {
                blast_radius: crate::fixed::Fixed::from_int(blast_radius),
                flight_ticks,
            })
        };
        // Каждый следующий снаряд отличается от первого одним полем.
        for shell in [
            shell,
            Shell {
                position: Vec2Fixed::from_ints(2, 1),
                ..shell
            },
            Shell {
                step: Vec2Fixed::from_ints(4, 3),
                ..shell
            },
            Shell {
                side: Side::Second,
                ..shell
            },
            Shell {
                ticks_left: 6,
                ..shell
            },
            Shell { damage: 7, ..shell },
            Shell {
                penetration: 9,
                ..shell
            },
            Shell {
                lob: some_lob(5, 9),
                ..shell
            },
            Shell {
                lob: some_lob(6, 9),
                ..shell
            },
            Shell {
                lob: some_lob(5, 8),
                ..shell
            },
            Shell {
                shooter: UnitId {
                    index: id.index + 1,
                    ..id
                },
                ..shell
            },
            Shell {
                shooter: UnitId {
                    generation: id.generation + 1,
                    ..id
                },
                ..shell
            },
        ] {
            world.shells = vec![shell];
            hashes.push(world.hash());
            world.shells = vec![shell, shell];
            hashes.push(world.hash());
        }
        for first in 0..hashes.len() {
            for second in (first + 1)..hashes.len() {
                assert_ne!(hashes[first], hashes[second], "{first} и {second}");
            }
        }
    }

    #[test]
    fn hash_depends_on_wrecks() {
        let mut world = World::new(0, Map::new(8, 8));
        let wreck = Wreck {
            cell: CellCoord { x: 2, y: 3 },
            heading: Vec2Fixed::from_ints(1, 0),
            disappears_at: Tick::from_raw(5),
        };
        let mut hashes = vec![world.hash()];
        for wreck in [
            wreck,
            Wreck {
                cell: CellCoord { x: 1, y: 3 },
                ..wreck
            },
            Wreck {
                cell: CellCoord { x: 2, y: 4 },
                ..wreck
            },
            Wreck {
                heading: Vec2Fixed::from_ints(0, 0),
                ..wreck
            },
            Wreck {
                heading: Vec2Fixed::from_ints(1, 1),
                ..wreck
            },
            Wreck {
                disappears_at: Tick::from_raw(6),
                ..wreck
            },
        ] {
            world.wrecks = vec![wreck];
            hashes.push(world.hash());
        }
        for first in 0..hashes.len() {
            for second in (first + 1)..hashes.len() {
                assert_ne!(hashes[first], hashes[second], "{first} и {second}");
            }
        }
    }

    #[test]
    fn hash_depends_on_move_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        let without_target = world.hash();

        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.path = vec![Vec2Fixed::from_ints(1, 2)];
        let with_target = world.hash();
        assert_ne!(with_target, without_target);

        // Цель в начале координат это не то же самое, что цели нет.
        let unit = world.units.get_mut(id).expect("юнит только что создан");
        unit.path = vec![Vec2Fixed::ZERO];
        assert_ne!(world.hash(), without_target);
        assert_ne!(world.hash(), with_target);
    }

    #[test]
    fn hash_depends_on_every_point_of_the_path() {
        let first_point = Vec2Fixed::from_ints(1, 2);
        let second_point = Vec2Fixed::from_ints(3, 4);

        // Три мира отличаются только оставшимся путём юнита.
        let mut hashes = Vec::new();
        for path in [
            vec![first_point],
            vec![first_point, second_point],
            vec![second_point, first_point],
        ] {
            let mut world = World::new(0, Map::new(8, 8));
            let id = world.units.spawn(Vec2Fixed::ZERO);
            let unit = world.units.get_mut(id).expect("юнит только что создан");
            unit.path = path;
            hashes.push(world.hash());
        }

        assert_ne!(hashes[0], hashes[1]);
        assert_ne!(hashes[0], hashes[2]);
        assert_ne!(hashes[1], hashes[2]);
    }

    #[test]
    fn applied_command_equals_target_set_by_hand() {
        let mut commanded = World::new(0, Map::new(8, 8));
        let id = commanded.units.spawn(Vec2Fixed::ZERO);
        commanded.schedule_command(Tick::ZERO, move_to(id, 3, 4));
        commanded.step();

        let mut by_hand = World::new(0, Map::new(8, 8));
        let id = by_hand.units.spawn(Vec2Fixed::ZERO);
        // Цель выставлена до шага: в мире с командой юнит в этом же
        // тике уже делает первый шаг к цели.
        let unit = by_hand.units.get_mut(id).expect("юнит только что создан");
        // Приказ ещё и снимает юнита с поста.
        unit.drive_along(vec![Vec2Fixed::from_ints(3, 4)]);
        by_hand.step();

        assert_eq!(commanded.hash(), by_hand.hash());
    }

    #[test]
    fn reference_hash_with_commands() {
        // Второй эталон: в хеш попадают применённая команда (цель
        // у юнита и восемь шагов к ней, тики 2-9) и команда, которая
        // ещё ждёт в очереди. Правила те же, что у `reference_hash`.
        //
        // Карта 64 на 64, как в прогонах `tools`: сценарий
        // `scenarios/two_units.txt` повторяет этот мир и обязан дать
        // это же число.
        let mut world = World::new(2026, Map::new(64, 64));
        let first = world.units.spawn(Vec2Fixed::from_ints(3, 4));
        let second = world.units.spawn(Vec2Fixed::from_ints(-5, 6));
        world.schedule_command(Tick::from_raw(2), move_to(first, 10, -20));
        world.schedule_command(Tick::from_raw(100), move_to(second, -30, 40));
        for _ in 0..10 {
            world.step();
        }

        assert_eq!(world.hash(), WorldHash::from_raw(0x72a5_a796_533a_db76));
    }

    /// Выполняет одно действие над миром: создать юнит, отметить живого,
    /// сделать шаг или поставить живому команду на один из ближайших тиков.
    fn apply(world: &mut World, kind: u8, pick: usize, x: i32, y: i32) {
        if kind == 0 {
            world.units.spawn(Vec2Fixed::from_ints(x, y));
            return;
        }
        if kind == 2 {
            world.step();
            return;
        }
        let mut ids = Vec::new();
        for unit in world.units.iter() {
            ids.push(unit.id);
        }
        if ids.is_empty() {
            return;
        }
        let id = ids[pick % ids.len()];
        if kind == 1 {
            world.units.mark_for_removal(id);
            return;
        }
        // Задержка от 0 до 4 тиков берётся из того же случайного числа.
        let delay = x.unsigned_abs() % 5;
        let tick = Tick::from_raw(world.tick.raw() + delay);
        world.schedule_command(tick, move_to(id, x, y));
    }

    proptest! {
        /// Одни и те же действия над двумя мирами дают равные хеши
        /// после каждого действия.
        #[test]
        fn same_actions_give_same_hashes(
            seed in any::<u64>(),
            actions in prop::collection::vec(
                (0u8..4, any::<usize>(), -1000i32..1000, -1000i32..1000),
                0..100,
            ),
        ) {
            let mut first = World::new(seed, Map::new(8, 8));
            let mut second = World::new(seed, Map::new(8, 8));
            prop_assert_eq!(first.hash(), second.hash());
            for (kind, pick, x, y) in actions {
                apply(&mut first, kind, pick, x, y);
                apply(&mut second, kind, pick, x, y);
                prop_assert_eq!(first.hash(), second.hash());
            }
        }
    }
}
