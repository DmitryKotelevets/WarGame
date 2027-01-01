//! Тесты потерь и огневой мощи отряда в целом мире (шаг 9.2.1).
//!
//! Мир берёт параметры с бронёй и отрядами: `GameData::use_squads` даёт
//! пехоте пятерых бойцов по 40 здоровья. Отряд из одного живёт по прежним
//! правилам, и это проверяют остальные тесты: в образцовых параметрах
//! пехота именно такая.

use crate::armor::{Strike, expected_damage, strike, strike_top};
use crate::command::Command;
use crate::event::WorldEvent;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::map::Map;
use crate::shell::Shell;
use crate::squad::{reload_ticks_of_unit, soldiers_alive};
use crate::stance::Stance;
use crate::test_maps::disable_chase;
use crate::threat::threat_of;
use crate::unit::{Side, Unit, UnitId, UnitKind};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use crate::world_dump::unit_dump;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn squad_data() -> GameData {
    let mut data = GameData::reference_with_armor();
    data.use_squads();
    data
}

/// Мир 128 на 128 м, где никто сам не едет.
fn squad_world() -> World {
    let mut world = World::with_data(3, Map::new(64, 64), squad_data());
    disable_chase(&mut world);
    world
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит жив")
}

fn unit_mut(world: &mut World, id: UnitId) -> &mut Unit {
    world.units.get_mut(id).expect("юнит жив")
}

/// Юнит второй стороны, который не стреляет.
fn quiet_enemy(world: &mut World, at: Vec2Fixed, kind: UnitKind) -> UnitId {
    let id = world.create_unit(at, kind, Side::Second);
    unit_mut(world, id).stance = Stance::HoldFire;
    id
}

fn alive(world: &World, id: UnitId) -> u32 {
    let unit = unit(world, id);
    let stats = world.game_data.unit_stats(unit.kind);
    soldiers_alive(stats, unit.health).expect("это отряд")
}

/// Снаряд пушки, который попадёт в цель в (60, 60) в ближайшем шаге.
fn cannon_shell(world: &World, shooter: UnitId) -> Shell {
    let cannon = world.game_data.weapons[1];
    Shell {
        position: point(57, 60),
        step: point(4, 0),
        side: Side::First,
        ticks_left: 10,
        damage: cannon.damage,
        penetration: cannon.penetration,
        shooter,
        lob: None,
    }
}

/// Прямое попадание с запада.
fn direct(world: &World, target: UnitId, damage: u32, penetration: u32) -> Strike {
    let target = unit(world, target);
    strike(&world.game_data, target, point(1, 0), damage, penetration)
}

/// Взрыв гаубицы вплотную.
fn blast(world: &World, target: UnitId) -> u32 {
    let howitzer = world.game_data.weapons[2];
    let target = unit(world, target);
    strike_top(
        &world.game_data,
        target,
        howitzer.damage,
        howitzer.penetration,
    )
    .damage
}

#[test]
fn every_cannon_shell_kills_one_soldier() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    for left in [4, 3, 2, 1] {
        let shell = cannon_shell(&world, squad);
        world.shells.push(shell);
        world.step();
        assert_eq!(alive(&world, squad), left);
    }
    let shell = cannon_shell(&world, squad);
    world.shells.push(shell);
    world.step();
    assert!(world.units.get(squad).is_none());
}

#[test]
fn two_shells_in_one_tick_kill_two() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    let shell = cannon_shell(&world, squad);
    world.shells.push(shell);
    world.shells.push(shell);
    world.step();
    assert_eq!(alive(&world, squad), 3);
}

#[test]
fn direct_hit_is_limited_only_while_two_are_alive() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    let tank = quiet_enemy(&mut world, point(80, 60), UnitKind::Vehicle);
    // Здоровье отряда и урон пушки по нему. 41: двое живых.
    for (health, damage) in [(200, 40), (161, 40), (41, 40), (40, 60), (1, 60)] {
        unit_mut(&mut world, squad).health = health;
        let strike = direct(&world, squad, 60, 100);
        assert_eq!(strike.damage, damage, "здоровье {health}");
        assert!(strike.is_pierced);
        // Пуля слабее предела и отнимает свои пять.
        assert_eq!(direct(&world, squad, 5, 10).damage, 5);
    }
    // Машина не отряд: урон весь. Курс новой машины на восток, снаряд
    // приходит в корму.
    assert_eq!(direct(&world, tank, 60, 100).damage, 60);
}

#[test]
fn blast_hurts_every_living_soldier() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    let tank = quiet_enemy(&mut world, point(80, 60), UnitKind::Vehicle);
    for (health, damage) in [(200, 125), (80, 50), (40, 25)] {
        unit_mut(&mut world, squad).health = health;
        assert_eq!(blast(&world, squad), damage, "здоровье {health}");
    }
    assert_eq!(blast(&world, tank), 25);
}

#[test]
fn huge_blast_damage_does_not_overflow() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    let strike = strike_top(&world.game_data, unit(&world, squad), u32::MAX, 0);
    assert_eq!(strike.damage, u32::MAX);
}

#[test]
fn squad_shoots_more_rarely_after_losses() {
    for (health, reload) in [(200, 6), (160, 8), (120, 10), (80, 15), (40, 30)] {
        let mut world = squad_world();
        let squad = world.create_unit(point(60, 60), UnitKind::Infantry, Side::First);
        let enemy = quiet_enemy(&mut world, point(70, 60), UnitKind::Infantry);
        unit_mut(&mut world, squad).health = health;
        world.schedule_command(
            world.tick,
            Command::Attack {
                units: vec![squad],
                target: enemy,
            },
        );
        world.step();
        let shooter = unit(&world, squad);
        assert_eq!(shooter.reload_left, reload, "здоровье {health}");
        assert_eq!(reload_ticks_of_unit(&world.game_data, shooter), reload);
        let dump = unit_dump(&world, shooter);
        let line = format!("reload {reload} of {reload} ticks\n");
        assert!(dump.contains(&line), "{dump}");
    }
}

#[test]
fn started_reload_does_not_change_when_a_soldier_dies() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    unit_mut(&mut world, squad).reload_left = 5;
    let shell = cannon_shell(&world, squad);
    world.shells.push(shell);
    world.step();
    assert_eq!(alive(&world, squad), 4);
    assert_eq!(unit(&world, squad).reload_left, 4);
}

#[test]
fn target_choice_sees_the_squad_rules() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    let tank = world.create_unit(point(40, 60), UnitKind::Vehicle, Side::First);
    let howitzer = world.create_unit(point(20, 60), UnitKind::Artillery, Side::First);
    let data = &world.game_data;
    let expected = |shooter: UnitId| {
        let shooter = unit(&world, shooter);
        let weapon = data.weapon_of(shooter.kind).expect("вооружён");
        expected_damage(data, weapon, shooter, unit(&world, squad))
    };
    // 200 здоровья по 40 за выстрел: пять выстрелов, а не четыре по 60.
    assert_eq!(expected(tank), 40);
    assert_eq!(expected(howitzer), 125);
}

#[test]
fn squad_with_losses_is_less_dangerous() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    let threat =
        |world: &World| threat_of(&world.game_data, UnitKind::Infantry, unit(world, squad));
    // 1 плюс урон в секунду: 5 каждые 6 тиков это 25, каждые 15 это 10.
    assert_eq!(threat(&world), Fixed::from_int(26));
    unit_mut(&mut world, squad).health = 80;
    assert_eq!(threat(&world), Fixed::from_int(11));
}

#[test]
fn new_game_data_cuts_the_wait_of_a_squad_with_losses() {
    let mut world = squad_world();
    let squad = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    // Двое живых ждут до 15 тиков. С винтовкой вдвое быстрее до 8.
    let wounded = unit_mut(&mut world, squad);
    wounded.health = 80;
    wounded.reload_left = 15;
    let mut data = world.game_data.clone();
    data.weapons[0].reload_ticks = 3;
    world.schedule_command(world.tick, Command::SetGameData(Box::new(data)));
    world.step();
    // Шаг сам отнимает ещё один тик.
    assert_eq!(unit(&world, squad).reload_left, 7);
}

#[test]
fn two_squads_trade_soldiers_one_by_one() {
    let mut world = squad_world();
    let first = world.create_unit(point(60, 60), UnitKind::Infantry, Side::First);
    let second = world.create_unit(point(75, 60), UnitKind::Infantry, Side::Second);
    let mut before = [5, 5];
    let mut is_over = false;
    for _ in 0..1800 {
        world.step();
        for (place, id) in [first, second].into_iter().enumerate() {
            let now = match world.units.get(id) {
                Some(_) => alive(&world, id),
                None => 0,
            };
            assert!(now == before[place] || now + 1 == before[place]);
            before[place] = now;
        }
        is_over = world
            .events
            .iter()
            .any(|event| matches!(event, WorldEvent::Died(_)));
        if is_over {
            break;
        }
    }
    assert!(is_over, "за минуту никто не победил");
}
