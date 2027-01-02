//! «Болванчик»: временный противник обычной игры.
//!
//! Раз в минуту он шлёт в атаку всех своих юнитов без приказа и сразу
//! после этого получает подкрепление. Подкрепление стоит у базы до
//! следующей волны: подготовку атаки видно, а база не пустая. Настоящий
//! ИИ со стратегией и экономикой появится в вехе 14, этот нужен только
//! для того, чтобы было с кем воевать.
//!
//! Мир болванчик не меняет, а ставит в очередь те же команды, что игрок
//! (решение № 9). Памяти у него нет: ответ зависит только от мира
//! и номера тика. Поэтому прогон повторяется, а рестарту (`restart.rs`)
//! сбрасывать нечего.
//!
//! `bot_commands` ничего не знает о Bevy: в вехе 14 она переедет в крейт
//! `ai`. Видит болванчик всю карту, тумана войны ещё нет (веха 12).

use bevy::prelude::*;
use sim::TICKS_PER_SECOND;
use sim::command::Command;
use sim::unit::{AttackReason, Unit, UnitId, UnitKind, UnitState};
use sim::vec2::Vec2Fixed;

use crate::player::{ENEMY_SIDE, PLAYER_SIDE};
use crate::restart::StartPoint;
use crate::simulation::SimWorld;

/// Как часто повторяются атака и подкрепление, в тиках: раз в минуту.
const WAVE_PERIOD: u32 = 60 * TICKS_PER_SECOND;

/// Тик внутри периода, когда юниты уходят в атаку. До первой атаки
/// у игрока полминуты, чтобы осмотреться.
const ATTACK_AT: u32 = 30 * TICKS_PER_SECOND;

/// Тик внутри периода, когда приходит подкрепление. Чуть позже атаки:
/// прошлая волна успевает освободить места.
const REINFORCE_AT: u32 = 35 * TICKS_PER_SECOND;

/// Больше стольких юнитов у болванчика не бывает: иначе оставленная без
/// присмотра игра росла бы без конца.
const MAX_UNITS: usize = 40;

/// База болванчика: середина его стартового отряда. От неё считается,
/// какой юнит игрока ближайший.
fn base_point() -> Vec2Fixed {
    Vec2Fixed::from_ints(58, 115)
}

/// Кто и где появляется в подкреплении: ряд пехоты и ряд машин за
/// стартовым отрядом. Подобрано под карту `simulation::MAP_PATH`.
fn reinforcement() -> [(UnitKind, Vec2Fixed); 6] {
    [
        (UnitKind::Infantry, Vec2Fixed::from_ints(52, 121)),
        (UnitKind::Infantry, Vec2Fixed::from_ints(56, 121)),
        (UnitKind::Infantry, Vec2Fixed::from_ints(60, 121)),
        (UnitKind::Infantry, Vec2Fixed::from_ints(64, 121)),
        (UnitKind::Vehicle, Vec2Fixed::from_ints(55, 125)),
        (UnitKind::Vehicle, Vec2Fixed::from_ints(61, 125)),
    ]
}

/// Ставит команды болванчика на текущий тик. Работает в `FixedUpdate`
/// перед `simulation::advance`: шаг, который идёт следом, их и применит.
pub fn command_enemy(start: Res<StartPoint>, mut sim_world: ResMut<SimWorld>) {
    match *start {
        StartPoint::Game { .. } => {}
        // В сценарии все приказы записаны в файле: лишняя команда
        // изменила бы хеш прогона.
        StartPoint::Scenario { .. } => return,
    }
    let tick = sim_world.world.tick;
    for command in bot_commands(&sim_world.world) {
        sim_world.world.schedule_command(tick, command);
    }
}

/// Что болванчик приказывает на текущем тике мира. Почти всегда ничего.
fn bot_commands(world: &sim::world::World) -> Vec<Command> {
    let tick_in_period = world.tick.raw() % WAVE_PERIOD;
    if tick_in_period == ATTACK_AT {
        attack_commands(world)
    } else if tick_in_period == REINFORCE_AT {
        reinforce_commands(world)
    } else {
        Vec::new()
    }
}

/// Один приказ «иди с атакой» всем свободным. Пусто, если идти некому
/// или не к кому.
fn attack_commands(world: &sim::world::World) -> Vec<Command> {
    let mut units: Vec<UnitId> = Vec::new();
    for unit in world.units.iter() {
        if unit.side == ENEMY_SIDE && has_no_order(unit) {
            units.push(unit.id);
        }
    }
    if units.is_empty() {
        return Vec::new();
    }
    match nearest_player_unit(world) {
        Some(target) => vec![Command::AttackMove { units, target }],
        None => Vec::new(),
    }
}

/// Юнит не выполняет приказа: стоит, возвращается на своё место или сам
/// отвечает врагу с этого места. Остальные уже в атаке, и новый приказ
/// только сбил бы их.
fn has_no_order(unit: &Unit) -> bool {
    match unit.state {
        UnitState::Standing { .. } | UnitState::Returning { .. } => true,
        // Переход в укрытие это конец прежнего приказа, он меньше секунды.
        UnitState::Moving | UnitState::AttackMoving | UnitState::TakingCover { .. } => false,
        UnitState::Attacking { reason, .. } => match reason {
            AttackReason::OnGuard { .. } => true,
            AttackReason::Ordered | AttackReason::OnTheMove { .. } => false,
        },
    }
}

/// Где стоит ближайший к базе болванчика юнит игрока. Строгое сравнение:
/// из равных остаётся первый, то есть с меньшим номером.
fn nearest_player_unit(world: &sim::world::World) -> Option<Vec2Fixed> {
    let base = base_point();
    let mut nearest: Option<Vec2Fixed> = None;
    for unit in world.units.iter() {
        if unit.side != PLAYER_SIDE {
            continue;
        }
        let is_nearer = match nearest {
            Some(best) => (unit.position - base).length() < (best - base).length(),
            None => true,
        };
        if is_nearer {
            nearest = Some(unit.position);
        }
    }
    nearest
}

/// Команды создания подкрепления, целиком или никак: неполная волна
/// у предела только запутала бы.
fn reinforce_commands(world: &sim::world::World) -> Vec<Command> {
    let mut unit_count = 0;
    for unit in world.units.iter() {
        if unit.side == ENEMY_SIDE {
            unit_count += 1;
        }
    }
    let newcomers = reinforcement();
    if unit_count + newcomers.len() > MAX_UNITS {
        return Vec::new();
    }
    let mut commands = Vec::new();
    for (kind, position) in newcomers {
        commands.push(Command::SpawnUnit {
            kind,
            side: ENEMY_SIDE,
            position,
        });
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::{MAP_PATH, advance, load_map, new_sim_world};
    use sim::game_data::GameData;
    use sim::hash::WorldHash;
    use sim::map::Map;
    use std::path::Path;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Файл из корня репозитория: тесты запускаются из папки крейта.
    fn from_root(path: &str) -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        root.join(path).to_string_lossy().into_owned()
    }

    fn game_map() -> Map {
        load_map(&from_root(MAP_PATH)).expect("карта из репозитория")
    }

    /// Параметры настоящей игры, а не образцовые.
    fn game_data() -> GameData {
        let text = include_str!("../../../data/game.txt");
        data::parse::parse_game_data(text).expect("файл репозитория правильный")
    }

    /// Пустой ровный мир, доведённый до тика `tick`.
    fn empty_world_at(tick: u32) -> sim::world::World {
        let mut world = sim::world::World::with_data(1, Map::new(64, 64), GameData::reference());
        while world.tick.raw() < tick {
            world.step();
        }
        world
    }

    /// Номера юнитов и точка единственного приказа.
    fn attack_order(commands: &[Command]) -> (Vec<UnitId>, Vec2Fixed) {
        match commands {
            [Command::AttackMove { units, target }] => (units.clone(), *target),
            other => panic!("ожидался один AttackMove, а пришло {other:?}"),
        }
    }

    /// Приложение без окна: болванчик и шаг мира, как в `main.rs`.
    fn test_app(start: StartPoint, world: sim::world::World) -> App {
        let mut app = App::new();
        app.insert_resource(start)
            .insert_resource(SimWorld { world })
            .init_resource::<Time<Virtual>>()
            .add_systems(Update, (command_enemy, advance).chain());
        app
    }

    fn game_app() -> App {
        let world = new_sim_world(game_map(), game_data()).world;
        test_app(StartPoint::Game { map: game_map() }, world)
    }

    /// Сколько живых юнитов у игрока и у противника.
    fn count_sides(world: &sim::world::World) -> (usize, usize) {
        let mut player = 0;
        let mut enemy = 0;
        for unit in world.units.iter() {
            if unit.side == PLAYER_SIDE {
                player += 1;
            } else {
                enemy += 1;
            }
        }
        (player, enemy)
    }

    #[test]
    fn commands_come_only_at_their_ticks_every_minute() {
        let mut world = empty_world_at(0);
        world.create_unit(point(20, 20), UnitKind::Infantry, PLAYER_SIDE);
        world.create_unit(point(58, 112), UnitKind::Infantry, ENEMY_SIDE);

        // Команды здесь только спрашиваются, но не ставятся: мир стоит,
        // и ответ зависит от одного времени.
        let mut attacks = Vec::new();
        let mut reinforcements = Vec::new();
        while world.tick.raw() < 2 * WAVE_PERIOD {
            let commands = bot_commands(&world);
            match commands.as_slice() {
                [] => {}
                [Command::AttackMove { .. }] => attacks.push(world.tick.raw()),
                many => {
                    assert_eq!(many.len(), 6);
                    reinforcements.push(world.tick.raw());
                }
            }
            world.step();
        }
        // Числа записаны явно: 30 тиков в секунду, 30-я и 35-я секунды.
        assert_eq!(attacks, [900, 2700]);
        assert_eq!(reinforcements, [1050, 2850]);
    }

    #[test]
    fn only_free_enemy_units_are_sent() {
        let mut world = empty_world_at(ATTACK_AT);
        world.create_unit(point(20, 20), UnitKind::Infantry, PLAYER_SIDE);
        let post = point(58, 112);
        let target = world.create_unit(point(22, 20), UnitKind::Infantry, PLAYER_SIDE);
        let attacking = |reason| UnitState::Attacking { target, reason };
        // Состояние и ждёт ли такой юнит приказа.
        let cases = [
            (UnitState::Standing { post }, true),
            (UnitState::Returning { post }, true),
            (attacking(AttackReason::OnGuard { post }), true),
            (UnitState::TakingCover { post }, false),
            (UnitState::Moving, false),
            (UnitState::AttackMoving, false),
            (attacking(AttackReason::Ordered), false),
            (attacking(AttackReason::OnTheMove { goal: post }), false),
        ];
        let mut expected = Vec::new();
        for (state, is_free) in cases {
            let id = world.create_unit(post, UnitKind::Infantry, ENEMY_SIDE);
            world.units.get_mut(id).expect("только что создан").state = state;
            if is_free {
                expected.push(id);
            }
        }

        let (units, _) = attack_order(&bot_commands(&world));
        assert_eq!(units, expected);
    }

    #[test]
    fn target_is_the_player_unit_nearest_to_the_base() {
        let mut world = empty_world_at(ATTACK_AT);
        world.create_unit(point(58, 112), UnitKind::Infantry, ENEMY_SIDE);
        world.create_unit(point(58, 20), UnitKind::Infantry, PLAYER_SIDE);
        // Двое на равном расстоянии от базы: берётся первый.
        world.create_unit(point(48, 60), UnitKind::Infantry, PLAYER_SIDE);
        world.create_unit(point(68, 60), UnitKind::Infantry, PLAYER_SIDE);

        let (_, target) = attack_order(&bot_commands(&world));
        assert_eq!(target, point(48, 60));
    }

    #[test]
    fn no_attack_without_a_target_or_without_units() {
        let mut world = empty_world_at(ATTACK_AT);
        world.create_unit(point(58, 112), UnitKind::Infantry, ENEMY_SIDE);
        assert_eq!(bot_commands(&world), []);

        let mut world = empty_world_at(ATTACK_AT);
        world.create_unit(point(20, 20), UnitKind::Infantry, PLAYER_SIDE);
        assert_eq!(bot_commands(&world), []);

        // Подкрепление от игрока не зависит.
        assert_eq!(bot_commands(&empty_world_at(REINFORCE_AT)).len(), 6);
    }

    #[test]
    fn reinforcement_stops_at_the_limit() {
        let mut world = empty_world_at(REINFORCE_AT);
        // Юниты игрока в предел не входят.
        for _ in 0..50 {
            world.create_unit(point(20, 20), UnitKind::Infantry, PLAYER_SIDE);
        }
        for _ in 0..34 {
            world.create_unit(point(58, 112), UnitKind::Infantry, ENEMY_SIDE);
        }
        assert_eq!(bot_commands(&world).len(), 6);
        world.create_unit(point(58, 112), UnitKind::Infantry, ENEMY_SIDE);
        assert_eq!(bot_commands(&world), []);
    }

    #[test]
    fn reinforcement_has_room_on_the_game_map() {
        let mut world = new_sim_world(game_map(), game_data()).world;
        for (kind, position) in reinforcement() {
            let cell = world.map.cell_at(position).expect("место на карте");
            assert!(world.map.is_passable(cell), "{position:?}");
            let id = world.create_unit(position, kind, ENEMY_SIDE);
            let newcomer = world.units.get(id).expect("только что создан");
            let range = sim::attack::weapon_range(&world, kind).expect("все вооружены");
            for other in world.units.iter() {
                if other.id == id {
                    continue;
                }
                let distance = (other.position - position).length();
                assert!(
                    distance >= newcomer.radius + other.radius,
                    "{position:?} занято юнитом {:?}",
                    other.id
                );
                if other.side == PLAYER_SIDE {
                    assert!(distance > range, "{position:?} достаёт до игрока");
                }
            }
        }
    }

    #[test]
    fn enemy_leaves_its_base_and_gets_reinforced_in_the_game() {
        let mut app = game_app();
        for _ in 0..=ATTACK_AT {
            app.update();
        }
        let world = &app.world().resource::<SimWorld>().world;
        for unit in world.units.iter() {
            // Весь стартовый отряд ушёл, а игрок остался на месте.
            assert_eq!(
                unit.state == UnitState::AttackMoving,
                unit.side == ENEMY_SIDE
            );
        }

        for _ in ATTACK_AT..REINFORCE_AT {
            app.update();
        }
        // Первая волна к этому времени уже воюет, поэтому считаются только
        // стоящие у базы: это подкрепление, и оно в атаку не пошло.
        let world = &app.world().resource::<SimWorld>().world;
        let mut waiting = 0;
        for unit in world.units.iter() {
            if unit.side == ENEMY_SIDE && matches!(unit.state, UnitState::Standing { .. }) {
                waiting += 1;
            }
        }
        assert_eq!(waiting, 6);
    }

    #[test]
    fn three_minutes_give_the_same_hash_twice() {
        let mut hashes: Vec<WorldHash> = Vec::new();
        for _ in 0..2 {
            let mut app = game_app();
            for _ in 0..3 * WAVE_PERIOD {
                app.update();
            }
            hashes.push(app.world().resource::<SimWorld>().world.hash());
        }
        assert_eq!(hashes[0], hashes[1]);
    }

    #[test]
    fn bot_is_silent_in_a_scenario() {
        let scenario = scenario::files::load_scenario(&from_root("scenarios/enemy_line.txt"))
            .expect("сценарий из репозитория");
        // Мир обычной игры, но запущен сценарий: команд быть не должно.
        let world = new_sim_world(game_map(), game_data()).world;
        let map = game_map();
        let mut app = test_app(StartPoint::Scenario { scenario, map }, world);
        for _ in 0..=REINFORCE_AT {
            app.update();
        }
        let world = &app.world().resource::<SimWorld>().world;
        assert_eq!(count_sides(world), (13, 14));
        for unit in world.units.iter() {
            assert!(matches!(unit.state, UnitState::Standing { .. }));
        }
    }

    /// Не проверка, а замер для файла шага: как идёт игра, в которой
    /// игрок ничего не делает.
    #[test]
    #[ignore = "замер, запускается вручную"]
    fn measure_ten_idle_minutes() {
        let mut app = game_app();
        for tick in 0..10 * WAVE_PERIOD {
            app.update();
            if (tick + 1) % (15 * TICKS_PER_SECOND) == 0 {
                let world = &app.world().resource::<SimWorld>().world;
                let (player, enemy) = count_sides(world);
                println!("{} s: {player} / {enemy}", (tick + 1) / TICKS_PER_SECOND);
            }
        }
    }
}
