//! Тесты огня возле своих (шаг 8.6.2): сама проверка и её действие на выстрел,
//! выбор цели, приказ атаковать и погоню.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::command::Command;
use crate::event::WorldEvent;
use crate::fixed::Fixed;
use crate::friends_in_line::{Friends, is_shot_clear_of_friends};
use crate::game_data::GameData;
use crate::map::Map;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::target_choice::{THINK_PERIOD_TICKS, aimed_damage, choose_target};
use crate::test_maps::{disable_chase, make_tough};
use crate::unit::{Side, UNIT_RADIUS, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use proptest::prelude::*;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

/// Точка в сотых долях единицы.
fn hundredths(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::new(Fixed::from_ratio(x, 100), Fixed::from_ratio(y, 100))
}

/// Мир 128 на 128 без стен. Никто не гибнет и сам с места не едет.
fn world_with_seed(seed: u64) -> World {
    let mut world = World::with_data(seed, Map::new(64, 64), GameData::reference_with_armor());
    disable_chase(&mut world);
    make_tough(&mut world);
    world
}

fn world() -> World {
    world_with_seed(7)
}

fn ours(world: &mut World, at: Vec2Fixed, kind: UnitKind) -> UnitId {
    world.create_unit(at, kind, Side::First)
}

/// Свой, который не стреляет и с места не сходит.
fn quiet_friend(world: &mut World, at: Vec2Fixed) -> UnitId {
    let id = ours(world, at, UnitKind::Infantry);
    world.units.get_mut(id).expect("создан").stance = Stance::HoldFire;
    id
}

/// Враг, который не стреляет.
fn quiet_enemy(world: &mut World, at: Vec2Fixed, kind: UnitKind) -> UnitId {
    let id = world.create_unit(at, kind, Side::Second);
    world.units.get_mut(id).expect("создан").stance = Stance::HoldFire;
    id
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит жив")
}

fn order(world: &mut World, command: Command) {
    world.schedule_command(world.tick, command);
}

/// Кто и в кого стрелял за `ticks` тиков.
fn all_shots(world: &mut World, ticks: u32) -> Vec<(UnitId, UnitId)> {
    let mut shots = Vec::new();
    for _ in 0..ticks {
        world.step();
        for event in &world.events {
            if let WorldEvent::Shot(shot) = event {
                shots.push((shot.shooter, shot.target));
            }
        }
    }
    shots
}

/// Цели выстрелов юнита за `ticks` тиков.
fn shots(world: &mut World, shooter: UnitId, ticks: u32) -> Vec<UnitId> {
    let mut targets = Vec::new();
    for (who, target) in all_shots(world, ticks) {
        if who == shooter {
            targets.push(target);
        }
    }
    targets
}

/// Чист ли выстрел стоящего юнита в точку `to`.
fn is_clear(world: &World, shooter: UnitId, to: Vec2Fixed, friends: Friends) -> bool {
    let grid = SpatialGrid::build(&world.map, &world.units);
    let shooter = unit(world, shooter);
    let weapon = world.game_data.weapon_of(shooter.kind).expect("вооружён");
    is_shot_clear_of_friends(world, &grid, shooter, weapon, to, friends)
}

// --- Сама проверка ---

#[test]
fn only_a_friend_between_the_shooter_and_the_target_closes_the_line() {
    // Стрелок в (20, 60), цель в (50, 60).
    for (friend, clear) in [
        (point(35, 60), false),
        // Касание края круга закрывает, на сотую дальше уже нет.
        (point(35, 61), false),
        (hundredths(3500, 6101), true),
        (point(35, 59), false),
        // Сосед вплотную сбоку, за спиной и за целью.
        (point(20, 62), true),
        (point(18, 60), true),
        (point(51, 60), true),
        (point(52, 60), true),
    ] {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut world = world();
            let shooter = ours(&mut world, point(20, 60), kind);
            quiet_friend(&mut world, friend);
            let answer = is_clear(&world, shooter, point(50, 60), Friends::All);
            assert_eq!(answer, clear, "{kind:?}, свой в {friend:?}");
        }
    }
}

#[test]
fn enemy_on_the_line_does_not_close_it() {
    let mut world = world();
    let shooter = ours(&mut world, point(20, 60), UnitKind::Vehicle);
    quiet_enemy(&mut world, point(35, 60), UnitKind::Infantry);
    assert!(is_clear(&world, shooter, point(50, 60), Friends::All));
}

#[test]
fn moving_friend_counts_only_when_asked() {
    let mut world = world();
    let shooter = ours(&mut world, point(20, 60), UnitKind::Vehicle);
    let friend = quiet_friend(&mut world, point(35, 60));
    let to = point(50, 60);
    assert!(!is_clear(&world, shooter, to, Friends::Standing));
    world.units.get_mut(friend).expect("есть").path = vec![point(35, 90)];
    assert!(is_clear(&world, shooter, to, Friends::Standing));
    assert!(!is_clear(&world, shooter, to, Friends::All));
}

#[test]
fn howitzer_keeps_the_worst_blast_away_from_friends() {
    // На 40 м из 80 разброс 6 * 40 / 80 = 3, взрыв 5, юнит 1: всего 9.
    for (friend, clear) in [
        (point(60, 69), false),
        (hundredths(6000, 6902), true),
        (point(51, 60), false),
        // Под линией полёта.
        (point(35, 60), true),
    ] {
        let mut world = world();
        let shooter = ours(&mut world, point(20, 60), UnitKind::Artillery);
        quiet_friend(&mut world, friend);
        let answer = is_clear(&world, shooter, point(60, 60), Friends::All);
        assert_eq!(answer, clear, "свой в {friend:?}");
    }
}

#[test]
fn howitzer_does_not_count_itself() {
    // На 5 м опасный круг 6,4: стрелок внутри него.
    let mut world = world();
    let shooter = ours(&mut world, point(20, 60), UnitKind::Artillery);
    assert!(is_clear(&world, shooter, point(25, 60), Friends::All));
}

proptest! {
    /// Ответ сверяется с проверкой мелкими шагами: 400 точек отрезка.
    #[test]
    fn line_agrees_with_small_steps(
        to_x in -3000i32..=3000, to_y in -3000i32..=3000,
        friend_x in -3000i32..=3000, friend_y in -3000i32..=3000,
    ) {
        let mut world = world();
        let from = point(60, 60);
        let shooter = ours(&mut world, from, UnitKind::Vehicle);
        let to = from + hundredths(to_x, to_y);
        let friend = from + hundredths(friend_x, friend_y);
        quiet_friend(&mut world, friend);
        // Круги, которые накрывают сами концы отрезка, решает другое правило:
        // «между» меряется по центру. Его проверяют тесты выше.
        prop_assume!((friend - from).length() > UNIT_RADIUS);
        prop_assume!((friend - to).length() > UNIT_RADIUS);

        let mut nearest = Fixed::from_int(1000);
        for part in 0..=400 {
            let sample = from + (to - from).scale(Fixed::from_ratio(part, 400));
            nearest = nearest.min((sample - friend).length());
        }
        // Точки стоят не реже 0,11.
        let gap = Fixed::from_ratio(6, 100);
        let tiny = Fixed::from_ratio(1, 10_000);
        if is_clear(&world, shooter, to, Friends::All) {
            prop_assert!(nearest >= UNIT_RADIUS - tiny);
        } else {
            prop_assert!(nearest <= UNIT_RADIUS + gap);
        }
    }
}

// --- Выстрел ---

#[test]
fn nobody_fires_through_a_standing_friend() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let mut world = world();
        let shooter = ours(&mut world, point(20, 60), kind);
        quiet_friend(&mut world, point(30, 60));
        quiet_enemy(&mut world, point(45, 60), UnitKind::Infantry);
        assert_eq!(shots(&mut world, shooter, 200), vec![], "{kind:?}");
        let post = point(20, 60);
        assert_eq!(unit(&world, shooter).state, UnitState::Standing { post });
        assert_eq!(unit(&world, shooter).reload_left, 0);
    }
}

#[test]
fn passing_friend_delays_the_shot_but_does_not_move_the_shooter() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let mut world = world();
        let shooter = ours(&mut world, point(20, 60), kind);
        let target = quiet_enemy(&mut world, point(45, 60), UnitKind::Infantry);
        let units = vec![shooter];
        order(&mut world, Command::Attack { units, target });
        shots(&mut world, shooter, 10);
        // Свой проезжает поперёк линии.
        let friend = quiet_friend(&mut world, point(30, 50));
        let away = Command::MoveTo {
            unit: friend,
            target: point(30, 90),
        };
        order(&mut world, away);
        let mut count = 0;
        for _ in 0..200 {
            world.units.get_mut(shooter).expect("есть").reload_left = 0;
            let fired = shots(&mut world, shooter, 1).len();
            // Пока свой на линии, выстрела нет, хотя оружие заряжено. Выстрел
            // идёт до столкновений, поэтому место после шага то же.
            let aside = (unit(&world, friend).position.y - Fixed::from_int(60)).abs();
            assert!(fired == 0 || aside > UNIT_RADIUS, "{kind:?}: {aside:?}");
            count += fired;
            assert_eq!(unit(&world, shooter).position, point(20, 60), "{kind:?}");
        }
        assert!(count > 100, "{kind:?}: {count}");
    }
}

#[test]
fn tank_on_the_move_does_not_fire_through_a_friend() {
    for (has_friend, fires) in [(true, false), (false, true)] {
        let mut world = world();
        let tank = ours(&mut world, point(20, 60), UnitKind::Vehicle);
        quiet_enemy(&mut world, point(58, 60), UnitKind::Infantry);
        if has_friend {
            quiet_friend(&mut world, point(50, 60));
        }
        let drive = Command::MoveTo {
            unit: tank,
            target: point(40, 60),
        };
        order(&mut world, drive);
        let count = shots(&mut world, tank, 120).len();
        assert_eq!(count > 0, fires);
    }
}

#[test]
fn howitzer_is_silent_near_friends_even_when_ordered_and_stays() {
    let mut world = world();
    let howitzer = ours(&mut world, point(20, 60), UnitKind::Artillery);
    let friend = quiet_friend(&mut world, point(60, 66));
    let target = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
    let units = vec![howitzer];
    order(&mut world, Command::Attack { units, target });
    assert_eq!(shots(&mut world, howitzer, 300), vec![]);
    assert_eq!(unit(&world, howitzer).position, point(20, 60));
    // Приказ не брошен: свой уехал, и она стреляет.
    let away = Command::MoveTo {
        unit: friend,
        target: point(60, 90),
    };
    order(&mut world, away);
    assert!(!shots(&mut world, howitzer, 300).is_empty());
}

#[test]
fn howitzer_looks_where_the_target_will_be() {
    // Враг уходит от гаубицы к нашему бойцу: пока до него далеко, но снаряд
    // летит секунду, и враг за это время подойдёт.
    for (friend, fires) in [(point(60, 72), false), (point(60, 48), true)] {
        let mut world = world();
        let howitzer = ours(&mut world, point(20, 60), UnitKind::Artillery);
        quiet_friend(&mut world, friend);
        let target = quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
        let enemy = world.units.get_mut(target).expect("есть");
        enemy.path = vec![point(60, 100)];
        enemy.heading = point(0, 1);
        enemy.speed = Fixed::from_ratio(1, 4);
        enemy.state = UnitState::Moving;
        let units = vec![howitzer];
        order(&mut world, Command::Attack { units, target });
        assert_eq!(!shots(&mut world, howitzer, 1).is_empty(), fires);
    }
}

#[test]
fn howitzer_sees_friends_beyond_its_range() {
    // Враг почти на краю дальности 80 м, свой за ним, уже за краем.
    let mut world = world();
    let howitzer = ours(&mut world, point(20, 60), UnitKind::Artillery);
    quiet_friend(&mut world, point(107, 60));
    quiet_enemy(&mut world, point(99, 60), UnitKind::Infantry);
    for _ in 0..THINK_PERIOD_TICKS {
        world.step();
        let post = point(20, 60);
        assert_eq!(unit(&world, howitzer).state, UnitState::Standing { post });
    }
}

#[test]
fn guarding_howitzer_does_not_creep_towards_an_enemy_near_friends() {
    let mut world = world();
    world.game_data.defensive_chase = Fixed::from_int(10);
    let howitzer = ours(&mut world, point(20, 60), UnitKind::Artillery);
    // На 70 м опасный круг 11,25, а с 60 м он был бы 10,5: своего в 11 м
    // от врага он бы уже не накрыл.
    quiet_friend(&mut world, point(90, 71));
    quiet_enemy(&mut world, point(90, 60), UnitKind::Infantry);
    assert_eq!(shots(&mut world, howitzer, 300), vec![]);
    assert_eq!(unit(&world, howitzer).position, point(20, 60));
}

#[test]
fn no_blast_ever_reaches_a_standing_friend() {
    let mut explosions = 0;
    for seed in 0..200 {
        let mut world = world_with_seed(seed);
        let howitzer = ours(&mut world, point(20, 60), UnitKind::Artillery);
        // Чуть дальше опасного круга 9 м.
        quiet_friend(&mut world, hundredths(6000, 6902));
        quiet_friend(&mut world, hundredths(6902, 6000));
        quiet_enemy(&mut world, point(60, 60), UnitKind::Infantry);
        for _ in 0..120 {
            world.step();
            for event in &world.events {
                match event {
                    WorldEvent::Exploded(_) => explosions += 1,
                    WorldEvent::Hit(hit) => {
                        assert_eq!(unit(&world, hit.target).side, Side::Second);
                        assert_eq!(hit.shooter, howitzer);
                    }
                    WorldEvent::Shot(_) | WorldEvent::ModuleBroken(_) | WorldEvent::Died(_) => {}
                }
            }
        }
    }
    assert!(explosions >= 200, "взрывов {explosions}");
}

// --- Выбор цели ---

#[test]
fn open_enemy_is_chosen_over_a_better_one_behind_a_standing_friend() {
    let mut world = world();
    let tank = ours(&mut world, point(30, 60), UnitKind::Vehicle);
    let friend = quiet_friend(&mut world, point(36, 60));
    // Раненая пехота рядом выгоднее далёкой целой.
    let hidden = quiet_enemy(&mut world, point(44, 60), UnitKind::Infantry);
    world.units.get_mut(hidden).expect("есть").health = 1;
    let open = quiet_enemy(&mut world, point(30, 95), UnitKind::Infantry);
    let choice = |world: &World| {
        let grid = SpatialGrid::build(&world.map, &world.units);
        choose_target(world, &grid, &aimed_damage(world), unit(world, tank))
    };
    assert_eq!(choice(&world), Some(open));
    world.units.get_mut(friend).expect("есть").path = vec![point(36, 90)];
    assert_eq!(choice(&world), Some(hidden), "едущий выбор не меняет");
}

// --- Приказ атаковать и «идти с атакой» ---

/// Колонна из пяти юнитов вдоль x, самый дальний от врага первый.
fn column(world: &mut World, kind: UnitKind) -> Vec<UnitId> {
    let mut units = Vec::new();
    for number in 0..5 {
        units.push(ours(world, point(20 + 4 * number, 60), kind));
    }
    units
}

#[test]
fn whole_column_finds_a_place_to_fire_from() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        for is_ordered in [true, false] {
            let mut world = world();
            let units = column(&mut world, kind);
            let target = quiet_enemy(&mut world, point(75, 60), UnitKind::Vehicle);
            // Без брони: винтовка танк в броне целью не берёт.
            world.game_data.vehicle.armor = GameData::reference().vehicle.armor;
            let command = if is_ordered {
                Command::Attack {
                    units: units.clone(),
                    target,
                }
            } else {
                Command::AttackMove {
                    units: units.clone(),
                    target: point(75, 60),
                }
            };
            order(&mut world, command);
            all_shots(&mut world, 900);
            // К этому времени все на местах и бьют с места.
            let places: Vec<_> = units.iter().map(|id| unit(&world, *id).position).collect();
            let late_shots = all_shots(&mut world, 200);
            for (number, id) in units.iter().enumerate() {
                let fired = late_shots.iter().any(|(shooter, _)| shooter == id);
                assert!(fired, "{kind:?}, приказ {is_ordered}: {number} молчит");
                let moved = (unit(&world, *id).position - places[number]).length();
                assert!(moved < Fixed::from_int(1), "{number} мечется: {moved:?}");
                let to = unit(&world, target).position;
                assert!(is_clear(&world, *id, to, Friends::All), "{number}: сквозь");
            }
        }
    }
}

// --- Погоня ---

#[test]
fn guard_in_the_rear_comes_out_to_fire_and_a_holding_one_stays() {
    for (stance, comes_out) in [(Stance::Defensive, true), (Stance::HoldPosition, false)] {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut world = world();
            world.game_data.defensive_chase = Fixed::from_int(10);
            let rear = ours(&mut world, point(20, 60), kind);
            world.units.get_mut(rear).expect("есть").stance = stance;
            quiet_friend(&mut world, point(24, 60));
            quiet_enemy(&mut world, point(45, 60), UnitKind::Infantry);
            let targets = shots(&mut world, rear, 300);
            assert_eq!(!targets.is_empty(), comes_out, "{kind:?} {stance:?}");
            // Вышел и стоит, а не ходит туда и обратно.
            let place = unit(&world, rear).position;
            for _ in 0..30 {
                shots(&mut world, rear, THINK_PERIOD_TICKS);
                assert_eq!(unit(&world, rear).position, place, "{kind:?} {stance:?}");
            }
            assert_eq!(place != point(20, 60), comes_out, "{kind:?} {stance:?}");
        }
    }
}

#[test]
fn guard_stays_when_friends_would_still_be_in_the_way() {
    let mut world = world();
    world.game_data.defensive_chase = Fixed::from_int(10);
    let rear = ours(&mut world, point(20, 60), UnitKind::Infantry);
    // Ближе 10 м от поста места для выстрела нет: свой стоит дальше.
    quiet_friend(&mut world, point(36, 60));
    quiet_enemy(&mut world, point(45, 60), UnitKind::Infantry);
    for _ in 0..200 {
        world.step();
        assert_eq!(unit(&world, rear).position, point(20, 60));
    }
}
