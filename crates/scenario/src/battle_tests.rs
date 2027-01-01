//! Тесты боя на сценариях репозитория.
//!
//! Правила боя по одному проверены в `sim`. Здесь они работают вместе:
//! бой идёт от первого приказа до победы, и проверяется его исход.
//! Хеши этих же сценариев сверяет `determinism.rs`: хеш ловит любое
//! изменение, но не говорит, правильно ли ведёт себя мир.
//!
//! Бой идёт на образцовых параметрах из кода, а не на `data/game.txt`:
//! тесты проверяют правила, и правка баланса не должна их ронять
//! (решение № 89).
//!
//! В модуле только тесты, в программу он не попадает.

use crate::determinism::load;
use crate::parse::Scenario;
use crate::run::build_world;
use sim::armor::ArmorSide;
use sim::event::WorldEvent;
use sim::fixed::Fixed;
use sim::map::Map;
use sim::modules::Module;
use sim::unit::{Side, Unit, UnitId, UnitKind, UnitState};
use sim::vec2::Vec2Fixed;
use sim::world::World;

/// Идентификаторы юнитов нового мира. Место в списке это номер юнита
/// в сценарии.
fn unit_ids(world: &World) -> Vec<UnitId> {
    world.units.iter().map(|unit| unit.id).collect()
}

/// Сколько в мире живых юнитов стороны `side`.
fn count_of(world: &World, side: Side) -> usize {
    world.units.iter().filter(|unit| unit.side == side).count()
}

fn is_standing(unit: &Unit) -> bool {
    matches!(unit.state, UnitState::Standing { .. })
}

/// Номера юнитов сценария, доживших до конца прогона.
fn survivors(scenario: &Scenario, map: &Map) -> Vec<usize> {
    // Копия карты: мир забирает её себе, а вызывающему она ещё нужна.
    let mut world = build_world(scenario, map.clone());
    let ids = unit_ids(&world);
    for _ in 0..scenario.ticks {
        world.step();
    }
    let mut numbers = Vec::new();
    for (number, id) in ids.iter().enumerate() {
        if world.units.get(*id).is_some() {
            numbers.push(number);
        }
    }
    numbers
}

#[test]
fn battle_ends_with_the_victory_of_one_side() {
    let (scenario, map) = load("battle.txt");
    let mut world = build_world(&scenario, map);
    let ids = unit_ids(&world);

    let mut dead: Vec<UnitId> = Vec::new();
    let mut dead_vehicles = 0;
    let mut most_wrecks = 0;
    for _ in 0..scenario.ticks {
        world.step();
        // Событие живёт один тик, поэтому гибель считается по ходу боя.
        for event in &world.events {
            match event {
                WorldEvent::Died(died) => {
                    dead.push(died.unit);
                    if died.kind == UnitKind::Vehicle {
                        dead_vehicles += 1;
                    }
                }
                WorldEvent::Shot(_)
                | WorldEvent::Hit(_)
                | WorldEvent::Exploded(_)
                | WorldEvent::ModuleBroken(_) => {}
            }
        }
        most_wrecks = most_wrecks.max(world.wrecks.len());
    }

    // Победа: у второй стороны никого, у первой есть живые.
    assert_eq!(count_of(&world, Side::Second), 0);
    assert!(count_of(&world, Side::First) > 0);

    // Бой кончился: никто не едет и не целится, снарядов в воздухе нет.
    for unit in world.units.iter() {
        assert!(is_standing(unit), "{:?}: {:?}", unit.id, unit.state);
    }
    assert!(world.shells.is_empty());

    // О каждом исчезнувшем сообщили ровно один раз, о живых ни разу.
    for (number, id) in ids.iter().enumerate() {
        let reports = dead.iter().filter(|dead_id| *dead_id == id).count();
        let expected = if world.units.get(*id).is_some() { 0 } else { 1 };
        assert_eq!(reports, expected, "юнит {number}");
    }

    // Каждая погибшая машина оставила остов, и все они уже исчезли.
    assert!(dead_vehicles > 0);
    assert_eq!(most_wrecks, dead_vehicles);
    assert!(world.wrecks.is_empty());
}

#[test]
fn stronger_side_wins_the_battle_with_twenty_seeds() {
    let (mut scenario, map) = load("battle.txt");
    for seed in 1..=20 {
        scenario.seed = seed;
        let alive = survivors(&scenario, &map);
        assert!(!alive.is_empty(), "сид {seed}: погибли все");
        // Первая сторона это юниты 0-9.
        for number in alive {
            assert!(number < 10, "сид {seed}: жив юнит {number}");
        }
    }
}

#[test]
fn side_itself_gives_no_advantage() {
    let (scenario, map) = load("battle.txt");
    // Тот же бой, но стороны поменялись именами. Места, порядок создания
    // и приказы прежние.
    let mut swapped = scenario.clone();
    for unit in &mut swapped.units {
        unit.side = match unit.side {
            Side::First => Side::Second,
            Side::Second => Side::First,
        };
    }
    assert_eq!(survivors(&swapped, &map), survivors(&scenario, &map));
}

#[test]
fn each_stance_treats_its_enemy_in_its_own_way() {
    let (scenario, map) = load("stances.txt");
    let mut world = build_world(&scenario, map);
    let ids = unit_ids(&world);
    let posts: Vec<Vec2Fixed> = world.units.iter().map(|unit| unit.position).collect();

    // Для каждой из четырёх машин: как далеко она уезжала от поста
    // и в кого стреляла.
    let mut farthest = [Fixed::ZERO; 4];
    let mut targets: [Vec<UnitId>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for _ in 0..scenario.ticks {
        world.step();
        for number in 0..4 {
            let vehicle = world.units.get(ids[number]).expect("в машины не стреляют");
            let distance = (vehicle.position - posts[number]).length();
            farthest[number] = farthest[number].max(distance);
        }
        for event in &world.events {
            match event {
                WorldEvent::Shot(shot) => {
                    let shooter = ids.iter().position(|id| *id == shot.shooter);
                    let number = shooter.expect("стрелок из сценария");
                    assert!(number < 4, "стрелял враг {number}");
                    targets[number].push(shot.target);
                }
                WorldEvent::Hit(_)
                | WorldEvent::Exploded(_)
                | WorldEvent::ModuleBroken(_)
                | WorldEvent::Died(_) => {}
            }
        }
    }

    // Агрессивная и оборонительная: съехали с поста не дальше предела
    // и убили своего врага с одного выстрела. Допуск 1/64 на округление.
    // Агрессивной нужно больше, чем разрешено оборонительной.
    let rounding = Fixed::from_ratio(1, 64);
    assert!(farthest[0] > Fixed::from_int(10), "{:?}", farthest[0]);
    assert!(farthest[0] <= Fixed::from_int(30) + rounding);
    assert!(farthest[3] > Fixed::from_int(1), "{:?}", farthest[3]);
    assert!(farthest[3] <= Fixed::from_int(10) + rounding);
    for number in [0, 3] {
        assert_eq!(targets[number], vec![ids[number + 4]], "машина {number}");
        assert!(world.units.get(ids[number + 4]).is_none());
    }

    // «Держать позицию» и «не стрелять»: ни шага и ни выстрела.
    for number in [1, 2] {
        assert_eq!(farthest[number], Fixed::ZERO, "машина {number}");
        assert!(targets[number].is_empty(), "машина {number}");
        assert!(world.units.get(ids[number + 4]).is_some());
    }

    // К концу все четыре стоят точно на своих постах.
    for number in 0..4 {
        let vehicle = world.units.get(ids[number]).expect("в машины не стреляют");
        assert!(is_standing(vehicle), "машина {number}");
        assert_eq!(vehicle.position, posts[number], "машина {number}");
    }
}

#[test]
fn only_the_armed_and_willing_turret_fires_while_driving_by() {
    let (scenario, map) = load("drive_by.txt");
    let mut world = build_world(&scenario, map);
    let ids = unit_ids(&world);
    let mut targets: Vec<UnitId> = Vec::new();
    for _ in 0..scenario.ticks {
        world.step();
        for event in &world.events {
            match event {
                WorldEvent::Shot(shot) => {
                    assert_eq!(shot.shooter, ids[0]);
                    let shooter = world.units.get(ids[0]).expect("в машины не стреляют");
                    assert!(!shooter.path.is_empty(), "стрелял стоя");
                    targets.push(shot.target);
                }
                WorldEvent::Hit(_)
                | WorldEvent::Exploded(_)
                | WorldEvent::ModuleBroken(_)
                | WorldEvent::Died(_) => {}
            }
        }
    }
    // Первый танк стрелял по обоим врагам у своей дороги.
    for enemy in [3, 4] {
        assert!(targets.contains(&ids[enemy]), "враг {enemy}: {targets:?}");
    }
    // Доехали все трое.
    for (number, y) in [(0, 30), (1, 70), (2, 110)] {
        let unit = world.units.get(ids[number]).expect("в них не стреляют");
        assert!(is_standing(unit), "юнит {number}");
        assert_eq!(unit.position, Vec2Fixed::from_ints(118, y));
    }
}

#[test]
fn flank_attack_wins_the_battle_that_is_lost_head_on() {
    let (scenario, map) = load("flank.txt");
    let mut world = build_world(&scenario, map);
    let ids = unit_ids(&world);
    let head_on = [ids[0], ids[1]];
    let flanker = ids[6];
    let mut front_hits = 0;
    let mut side_hits = 0;
    for _ in 0..scenario.ticks {
        world.step();
        for event in &world.events {
            match event {
                WorldEvent::Hit(hit) => {
                    let tick = world.tick;
                    if head_on.contains(&hit.shooter) {
                        assert_eq!(hit.strike.side, ArmorSide::Front, "{tick:?}");
                        assert!(!hit.strike.is_pierced, "{tick:?}");
                        front_hits += 1;
                    } else if hit.shooter == flanker {
                        assert_eq!(hit.strike.side, ArmorSide::Side, "{tick:?}");
                        assert!(hit.strike.is_pierced, "{tick:?}");
                        side_hits += 1;
                    }
                }
                WorldEvent::Shot(_)
                | WorldEvent::Exploded(_)
                | WorldEvent::ModuleBroken(_)
                | WorldEvent::Died(_) => {}
            }
        }
    }
    // В лоб: оба погибли, все трое врагов живы.
    assert!(front_hits > 0);
    for number in [0, 1] {
        assert!(world.units.get(ids[number]).is_none(), "танк {number}");
    }
    for number in [2, 3, 4] {
        assert!(world.units.get(ids[number]).is_some(), "враг {number}");
    }
    // С борта: оба живы, врагов нет. Почти всё сделал заходивший с борта:
    // на троих нужно 15 попаданий, одно заменил огонь первого в лоб.
    assert_eq!(side_hits, 14);
    for number in [5, 6] {
        assert!(world.units.get(ids[number]).is_some(), "танк {number}");
    }
    for number in [7, 8, 9] {
        assert!(world.units.get(ids[number]).is_none(), "враг {number}");
    }
}

#[test]
fn every_broken_module_stops_its_own_work_until_repaired() {
    let (scenario, map) = load("modules.txt");
    let mut world = build_world(&scenario, map);
    let ids = unit_ids(&world);
    let (tracks_tank, engine_tank, gun_tank) = (ids[0], ids[2], ids[4]);
    let slow_speed = world.game_data.vehicle.max_speed / Fixed::from_int(3);

    // Что выбито у наших, по порядку событий.
    let mut broken = Vec::new();
    // Сколько тиков каждый провёл с выбитым модулем.
    let mut broken_ticks = [0, 0, 0];
    let mut shots_after_repair = 0;
    for _ in 0..scenario.ticks {
        let tracks_before = alive(&world, tracks_tank);
        let engine_before = alive(&world, engine_tank);
        let gun_before = alive(&world, gun_tank);
        world.step();
        let tick = world.tick;
        let tracks_now = alive(&world, tracks_tank);
        let engine_now = alive(&world, engine_tank);
        let gun_now = alive(&world, gun_tank);

        // Модуль выбивают в конце тика, а чинят в начале. Поэтому он точно
        // не работал весь тик, если выбит и до шага, и после.
        if tracks_before.modules.tracks > 0 && tracks_now.modules.tracks > 0 {
            assert_eq!(tracks_before.position, tracks_now.position, "{tick:?}");
            broken_ticks[0] += 1;
        }
        if engine_before.modules.engine > 0 && engine_now.modules.engine > 0 {
            assert!(engine_now.speed <= slow_speed, "{tick:?}");
            assert!(engine_now.speed > Fixed::ZERO, "{tick:?}");
            broken_ticks[1] += 1;
        }
        let gun_is_broken = gun_before.modules.gun > 0 && gun_now.modules.gun > 0;
        if gun_is_broken {
            broken_ticks[2] += 1;
        }
        for event in &world.events {
            match event {
                WorldEvent::ModuleBroken(event) => {
                    if [tracks_tank, engine_tank, gun_tank].contains(&event.unit) {
                        broken.push((event.unit, event.module));
                    }
                }
                WorldEvent::Shot(shot) => {
                    if shot.shooter == gun_tank {
                        assert!(!gun_is_broken, "{tick:?}");
                        if broken_ticks[2] > 0 {
                            shots_after_repair += 1;
                        }
                    }
                }
                WorldEvent::Exploded(_) | WorldEvent::Hit(_) | WorldEvent::Died(_) => {}
            }
        }
    }

    // У каждого выбит только свой модуль.
    assert_eq!(
        broken,
        vec![
            (engine_tank, Module::Engine),
            (gun_tank, Module::Gun),
            (tracks_tank, Module::Tracks),
        ]
    );
    // Никто не простоял меньше полного ремонта.
    for ticks in broken_ticks {
        assert!(ticks >= 749, "{broken_ticks:?}");
    }
    // После ремонта двое доехали, третий снова стреляет.
    for (id, goal) in [(tracks_tank, (110, 16)), (engine_tank, (120, 64))] {
        let unit = alive(&world, id);
        assert!(is_standing(&unit), "{id:?}");
        assert_eq!(unit.position, Vec2Fixed::from_ints(goal.0, goal.1));
    }
    assert!(shots_after_repair > 0);
}

/// Копия юнита, который обязан быть жив. Копия, потому что тест сравнивает
/// его до шага и после, а шаг меняет мир.
fn alive(world: &World, id: UnitId) -> Unit {
    match world.units.get(id) {
        Some(unit) => unit.clone(),
        None => panic!("{id:?} погиб к тику {:?}", world.tick),
    }
}

/// Ряд клеток стены, в котором стоит проход: y от 40 до 42.
const WALL_ROW: i64 = 20;
/// Клетки прохода: x от 84 до 88.
const PASS_CELLS: [i64; 2] = [42, 43];

/// Кто из живых машин группы сейчас в проходе, а кто в ряду стены вне его.
fn crossing_wall(world: &World, group: &[UnitId]) -> (Vec<UnitId>, Vec<UnitId>) {
    let mut in_the_pass = Vec::new();
    let mut elsewhere = Vec::new();
    for id in group {
        let unit = world.units.get(*id).expect("в группу никто не стреляет");
        // Клетка это 2 на 2 метра.
        let column = unit.position.x.floor_to_int().div_euclid(2);
        let row = unit.position.y.floor_to_int().div_euclid(2);
        if row != WALL_ROW {
            continue;
        }
        if PASS_CELLS.contains(&column) {
            in_the_pass.push(*id);
        } else {
            elsewhere.push(*id);
        }
    }
    (in_the_pass, elsewhere)
}

#[test]
fn wrecks_close_the_pass_and_then_open_it() {
    let (scenario, map) = load("wreck_pass.txt");
    let mut world = build_world(&scenario, map);
    let ids = unit_ids(&world);
    let group = &ids[2..6];

    // До приказа ехать на север оба врага погибли и закрыли проход.
    while world.tick.raw() < 900 {
        world.step();
    }
    assert_eq!(count_of(&world, Side::Second), 0);
    let wreck_columns: Vec<i64> = world.wrecks.iter().map(|w| i64::from(w.cell.x)).collect();
    assert_eq!(wreck_columns, PASS_CELLS);
    for wreck in &world.wrecks {
        assert_eq!(i64::from(wreck.cell.y), WALL_ROW);
    }

    // На север: через стену все проехали, но не здесь.
    let mut went_around = false;
    while !world.wrecks.is_empty() {
        world.step();
        let (in_the_pass, elsewhere) = crossing_wall(&world, group);
        assert!(in_the_pass.is_empty(), "тик {:?}", world.tick);
        went_around = went_around || !elsewhere.is_empty();
    }
    assert!(went_around);
    // Остовы исчезли до приказа возвращаться, и группа уже на месте.
    assert!(world.tick.raw() < 3000);
    for id in group {
        let unit = world.units.get(*id).expect("в группу никто не стреляет");
        assert!(is_standing(unit));
        assert!(unit.position.y > Fixed::from_int(50), "{:?}", unit.position);
    }

    // Назад: каждая машина проехала через открывшийся проход.
    let mut passed: Vec<UnitId> = Vec::new();
    while world.tick.raw() < scenario.ticks {
        world.step();
        let (in_the_pass, elsewhere) = crossing_wall(&world, group);
        assert!(elsewhere.is_empty(), "тик {:?}", world.tick);
        for id in in_the_pass {
            if !passed.contains(&id) {
                passed.push(id);
            }
        }
    }
    assert_eq!(passed.len(), group.len());
    for id in group {
        let unit = world.units.get(*id).expect("в группу никто не стреляет");
        assert!(is_standing(unit));
        assert!(unit.position.y < Fixed::from_int(30), "{:?}", unit.position);
    }
}

#[test]
fn group_keeps_its_ordered_facing_and_turns_to_a_passing_threat() {
    let (scenario, map) = load("facing.txt");
    let mut world = build_world(&scenario, map);
    let ids = unit_ids(&world);
    let (tanks, soldier, enemy) = (&ids[0..3], ids[3], ids[4]);
    let north = Vec2Fixed::from_ints(0, 1);

    // До выезда врага все приехали и стоят по курсу.
    while world.tick.raw() < 300 {
        world.step();
    }
    for id in &ids[0..4] {
        assert!(is_standing(&alive(&world, *id)));
        assert_eq!(alive(&world, *id).heading, north, "{id:?}");
    }

    // Каждый танк хотя бы раз смотрел точно на врага, пехотинец никогда.
    let mut faced_the_enemy = [false; 3];
    while world.tick.raw() < scenario.ticks {
        world.step();
        for (number, id) in tanks.iter().enumerate() {
            let tank = alive(&world, *id);
            let to_enemy = (alive(&world, enemy).position - tank.position).normalize();
            if tank.threat == Some(enemy) && to_enemy == Some(tank.heading) {
                faced_the_enemy[number] = true;
            }
        }
        assert_eq!(alive(&world, soldier).heading, north);
    }
    assert_eq!(faced_the_enemy, [true; 3]);
    for id in tanks {
        assert_eq!(alive(&world, *id).threat, None);
        assert_eq!(alive(&world, *id).heading, north, "{id:?}");
    }
}
