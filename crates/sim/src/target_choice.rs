//! Выбор цели: кого из врагов на дальности атаковать выгоднее.
//!
//! Каждому врагу ставится оценка, берётся наибольшая:
//!
//! ```text
//! угроза / время на уничтожение * близость
//! ```
//!
//! - угроза: 1 плюс урон его оружия в секунду по моей слабой стороне
//!   (`threat.rs`). Единица, чтобы целью был и тот, кто мне не опасен;
//! - время: сколько моих выстрелов нужно на его нынешнее здоровье,
//!   в секундах. Поэтому раненый выгоднее целого. Урон берётся по той
//!   стороне, которой враг сейчас повёрнут (`armor.rs`), поэтому
//!   подставивший борт выгоднее стоящего лбом. Кому урона нет совсем,
//!   тот не цель. Как и тот, кто ближе наименьшей дальности оружия
//!   или закрыт от прямого выстрела стеной (`line_of_fire.rs`). Или если
//!   выстрел заденет стоящего своего (`friends_in_line.rs`);
//! - близость: от 1 вплотную до 1/2 на краю дальности;
//! - врага, которого и так добивают свои, оценка вдвое меньше;
//! - у нынешней цели оценка на четверть больше: иначе юнит метался бы
//!   между почти равными.
//!
//! Юнит думает не каждый тик, а раз в `THINK_PERIOD_TICKS`, и соседние
//! номера думают в разные тики (`is_thinking`). Так поиск не ложится
//! на один тик, и отряд не меняет цель весь разом.
//!
//! Что делать с выбранной целью, решает `attack.rs`.

use crate::TICKS_PER_SECOND;
use crate::armor::expected_damage;
use crate::avoidance::slot_of;
use crate::fixed::{FRACTION_BITS, Fixed};
use crate::friends_in_line::{Friends, danger_margin, friends_around, is_clear_of_friends};
use crate::game_data::WeaponStats;
use crate::line_of_fire::can_fire_at;
use crate::spatial_grid::SpatialGrid;
use crate::squad::reload_ticks_of_unit;
use crate::threat::threat_of;
use crate::tick::Tick;
use crate::unit::{Unit, UnitId, UnitKind, UnitState};
use crate::world::World;

/// Раз во сколько тиков юнит выбирает цель: треть секунды.
pub const THINK_PERIOD_TICKS: u32 = 10;

/// Думает ли юнит в этом тике.
pub fn is_thinking(tick: Tick, id: UnitId) -> bool {
    // Остатки берутся до сложения, чтобы сумма не переполнилась.
    let shift = tick.raw() % THINK_PERIOD_TICKS + id.index % THINK_PERIOD_TICKS;
    shift.is_multiple_of(THINK_PERIOD_TICKS)
}

/// Сколько урона нанесёт каждому юниту один залп тех, кто в него сейчас
/// целится. Список идёт по номеру ячейки юнита.
///
/// Едущий к цели не считается: стрелять он начнёт ещё не скоро. А кто бьёт
/// по дороге, тот считается: его цель уже на дальности. Юнит с выбитым
/// орудием целится, но залпа не даст, и тоже не считается. Как и гаубица,
/// которой приказали бить врага ближе её наименьшей дальности.
pub fn aimed_damage(world: &World) -> Vec<u64> {
    let mut damage = vec![0; world.units.slot_count()];
    for unit in world.units.iter() {
        if !unit.is_gun_working() {
            continue;
        }
        let target = match aimed_target(unit) {
            Some(target) => target,
            None => continue,
        };
        // Цель могла исчезнуть, а в её ячейке уже жить другой.
        if let (Some(target), Some(weapon)) = (
            world.units.get(target),
            world.game_data.weapon_of(unit.kind),
        ) {
            if (target.position - unit.position).length() < weapon.min_range() {
                continue;
            }
            let expected = expected_damage(&world.game_data, weapon, unit, target);
            damage[slot_of(target)] += u64::from(expected);
        }
    }
    damage
}

/// В кого юнит целится, стоя на месте или проезжая мимо.
fn aimed_target(unit: &Unit) -> Option<UnitId> {
    match unit.state {
        UnitState::Attacking { target, .. } if unit.path.is_empty() => Some(target),
        UnitState::Moving => unit.passing_target,
        UnitState::Attacking { .. }
        | UnitState::Standing { .. }
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. }
        | UnitState::AttackMoving => None,
    }
}

/// Самый выгодный враг на дальности оружия. При равных оценках меньший
/// номер. `None`: врагов нет или юнит не может нанести урон.
///
/// `aimed` это ответ `aimed_damage` для этого же мира, `grid` построена
/// из нынешних позиций.
pub fn choose_target(
    world: &World,
    grid: &SpatialGrid,
    aimed: &[u64],
    unit: &Unit,
) -> Option<UnitId> {
    let weapon = world.game_data.weapon_of(unit.kind)?;
    let current = aimed_target(unit);
    let reload_ticks = reload_ticks_of_unit(&world.game_data, unit);

    let friends = friends_around(
        world,
        grid,
        unit,
        unit.position,
        weapon.range + danger_margin(weapon),
        Friends::Standing,
    );

    let mut best: Option<(UnitId, Fixed)> = None;
    // Соседи идут по порядку номеров: при равенстве остаётся первый.
    for id in grid.units_in_radius(unit.position, weapon.range) {
        let enemy = match world.units.get(id) {
            Some(enemy) => enemy,
            None => panic!("choose_target: {id:?} is not in the world: the grid is stale"),
        };
        if enemy.side == unit.side {
            continue;
        }
        let distance = (enemy.position - unit.position).length();
        if distance < weapon.min_range() {
            continue;
        }
        let damage = expected_damage(&world.game_data, weapon, unit, enemy);
        if damage == 0 {
            continue;
        }
        // Оружие, каким оно оказывается против этого врага и у этого стрелка.
        let weapon = WeaponStats {
            damage,
            reload_ticks,
            ..*weapon
        };
        let mut enemy_score = score(world, unit.kind, &weapon, enemy, distance);

        // Свой собственный залп добиванием не считается.
        let is_current = current == Some(id);
        let mut damage_of_others = aimed[slot_of(enemy)];
        if is_current {
            // Без орудия его залпа в сумме и не было.
            if unit.is_gun_working() {
                damage_of_others -= u64::from(weapon.damage);
            }
            enemy_score = enemy_score * Fixed::from_ratio(5, 4);
        }
        if damage_of_others >= u64::from(enemy.health) {
            enemy_score = enemy_score / Fixed::from_int(2);
        }

        let is_better = match best {
            Some((_, best_score)) => enemy_score > best_score,
            None => true,
        };
        // Стены и свои проверяются последними: это самые долгие проверки.
        let (from, to) = (unit.position, enemy.position);
        if is_better
            && can_fire_at(&world.map, &weapon, from, to)
            && is_clear_of_friends(&friends, &weapon, from, to)
        {
            best = Some((id, enemy_score));
        }
    }
    best.map(|(id, _)| id)
}

/// Оценка врага без поправок на нынешнюю цель и на добивание. `kind` это
/// вид того, кто выбирает: от его брони зависит, опасен ли ему враг.
fn score(
    world: &World,
    kind: UnitKind,
    weapon: &WeaponStats,
    enemy: &Unit,
    distance: Fixed,
) -> Fixed {
    let ticks_per_second = u64::from(TICKS_PER_SECOND);
    let threat = threat_of(&world.game_data, kind, enemy);

    let shots = enemy.health.div_ceil(weapon.damage);
    let seconds = capped_ratio(
        u64::from(shots) * u64::from(weapon.reload_ticks),
        ticks_per_second,
        1_000_000,
    );

    threat / seconds * closeness(distance, weapon.range)
}

/// Близость: от 1 вплотную до 1/2 на расстоянии `range`.
///
/// Для винтовки это ещё и вероятность попасть (`firing.rs`). Поэтому
/// оценка цели для неё считает ожидаемый урон, а не урон без промахов.
pub fn closeness(distance: Fixed, range: Fixed) -> Fixed {
    Fixed::ONE - distance / (range * Fixed::from_int(2))
}

/// Частное, но не больше `cap`. Урон и перезарядка из файла параметров
/// бывают любыми, а `Fixed` вмещает числа до двух миллиардов. Там, где
/// предел срабатывает, разница между врагами уже не важна.
pub fn capped_ratio(numerator: u64, denominator: u64, cap: i32) -> Fixed {
    // `u128`: сдвинутое на 32 бита произведение в `u64` не помещается.
    let raw = (u128::from(numerator) << FRACTION_BITS) / u128::from(denominator);
    let cap = Fixed::from_int(cap);
    match i64::try_from(raw) {
        Ok(raw) => Fixed::from_raw(raw).min(cap),
        Err(_) => cap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Map;
    use crate::unit::{AttackReason, Side};
    use crate::vec2::Vec2Fixed;
    use proptest::prelude::*;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn flat_world() -> World {
        World::new(0, Map::new(64, 64))
    }

    /// Мир, где в (60, 60) стоит стрелок вида `kind`.
    fn world_with_shooter(kind: UnitKind) -> (World, UnitId) {
        let mut world = flat_world();
        let shooter = world.create_unit(point(60, 60), kind, Side::First);
        (world, shooter)
    }

    fn enemy(world: &mut World, x: i32, y: i32, kind: UnitKind) -> UnitId {
        world.create_unit(point(x, y), kind, Side::Second)
    }

    fn set_health(world: &mut World, id: UnitId, health: u32) {
        world.units.get_mut(id).expect("юнит есть").health = health;
    }

    fn aim_at(world: &mut World, id: UnitId, target: UnitId) {
        world.units.get_mut(id).expect("юнит есть").state = UnitState::Attacking {
            target,
            reason: AttackReason::Ordered,
        };
    }

    fn choice(world: &World, shooter: UnitId) -> Option<UnitId> {
        let grid = SpatialGrid::build(&world.map, &world.units);
        let unit = world.units.get(shooter).expect("юнит есть");
        choose_target(world, &grid, &aimed_damage(world), unit)
    }

    /// Оценка без брони. Кому враг грозит, здесь всё равно: в образцовых
    /// параметрах урон по всем одинаковый.
    fn score(world: &World, weapon: &WeaponStats, enemy: &Unit, distance: Fixed) -> Fixed {
        super::score(world, UnitKind::Infantry, weapon, enemy, distance)
    }

    /// Оценка целого врага вида `target` вплотную, без поправок.
    fn base_score(shooter: UnitKind, target: UnitKind) -> Fixed {
        let mut world = flat_world();
        let id = enemy(&mut world, 60, 60, target);
        let weapon = world.game_data.weapon_of(shooter).expect("вооружён");
        let target = world.units.get(id).expect("юнит есть");
        score(&world, weapon, target, Fixed::ZERO)
    }

    #[test]
    fn scores_of_the_reference_units() {
        use UnitKind::{Infantry, Vehicle};
        // Угроза: пехота 1 + 5, техника 1 + 15. Время: 8 и 60 секунд
        // винтовкой, 4 и 20 секунд пушкой.
        for (shooter, target, threat, seconds) in [
            (Infantry, Infantry, 6, 8),
            (Infantry, Vehicle, 16, 60),
            (Vehicle, Infantry, 6, 4),
            (Vehicle, Vehicle, 16, 20),
        ] {
            assert_eq!(
                base_score(shooter, target),
                Fixed::from_ratio(threat, seconds),
                "{shooter:?} по {target:?}"
            );
        }
    }

    #[test]
    fn score_halves_at_the_edge_of_the_range() {
        let mut world = flat_world();
        let id = enemy(&mut world, 60, 60, UnitKind::Infantry);
        let weapon = world.game_data.weapon_of(UnitKind::Infantry).expect("есть");
        let target = world.units.get(id).expect("юнит есть");
        assert_eq!(
            score(&world, weapon, target, weapon.range),
            Fixed::from_ratio(3, 8)
        );
    }

    #[test]
    fn leftover_health_costs_a_whole_shot() {
        let mut world = flat_world();
        let id = enemy(&mut world, 60, 60, UnitKind::Infantry);
        // 41 здоровья по 5 урона это 9 выстрелов, по секунде каждый.
        set_health(&mut world, id, 41);
        let weapon = world.game_data.weapon_of(UnitKind::Infantry).expect("есть");
        let target = world.units.get(id).expect("юнит есть");
        let expected = Fixed::from_ratio(6, 9);
        assert_eq!(score(&world, weapon, target, Fixed::ZERO), expected);
    }

    #[test]
    fn huge_and_tiny_weapon_numbers_do_not_overflow() {
        for (damage, reload_ticks, health) in [
            (u32::MAX, 1, u32::MAX),
            (1, u32::MAX, u32::MAX),
            (u32::MAX, u32::MAX, 1),
        ] {
            let (mut world, shooter) = world_with_shooter(UnitKind::Infantry);
            for weapon in &mut world.game_data.weapons {
                weapon.damage = damage;
                weapon.reload_ticks = reload_ticks;
            }
            let target = enemy(&mut world, 70, 60, UnitKind::Infantry);
            set_health(&mut world, target, health);
            aim_at(&mut world, shooter, target);
            assert_eq!(choice(&world, shooter), Some(target));
        }
    }

    #[test]
    fn wounded_enemy_is_better_than_a_whole_one() {
        let (mut world, shooter) = world_with_shooter(UnitKind::Infantry);
        enemy(&mut world, 70, 60, UnitKind::Infantry);
        let wounded = enemy(&mut world, 50, 60, UnitKind::Infantry);
        set_health(&mut world, wounded, 20);
        assert_eq!(choice(&world, shooter), Some(wounded));
    }

    #[test]
    fn armed_enemy_is_better_but_an_unarmed_one_is_still_a_target() {
        let (mut world, shooter) = world_with_shooter(UnitKind::Vehicle);
        world.game_data.infantry.weapon = None;
        world.game_data.infantry.max_health = 300;
        let unarmed = enemy(&mut world, 70, 60, UnitKind::Infantry);
        assert_eq!(choice(&world, shooter), Some(unarmed));
        let armed = enemy(&mut world, 50, 60, UnitKind::Vehicle);
        assert_eq!(choice(&world, shooter), Some(armed));
    }

    #[test]
    fn near_enemy_is_better_and_the_lower_index_breaks_a_tie() {
        let (mut world, shooter) = world_with_shooter(UnitKind::Infantry);
        world.create_unit(point(62, 60), UnitKind::Infantry, Side::First);
        enemy(&mut world, 60, 80, UnitKind::Infantry);
        let first = enemy(&mut world, 60, 50, UnitKind::Infantry);
        enemy(&mut world, 60, 70, UnitKind::Infantry);
        assert_eq!(choice(&world, shooter), Some(first));
    }

    #[test]
    fn enemies_out_of_range_and_harmless_weapons_give_no_target() {
        let (mut world, shooter) = world_with_shooter(UnitKind::Infantry);
        enemy(&mut world, 91, 60, UnitKind::Infantry);
        assert_eq!(choice(&world, shooter), None);
        let target = enemy(&mut world, 90, 60, UnitKind::Infantry);
        assert_eq!(choice(&world, shooter), Some(target));
        world.game_data.weapons[0].damage = 0;
        assert_eq!(choice(&world, shooter), None);
        world.game_data.infantry.weapon = None;
        assert_eq!(choice(&world, shooter), None);
    }

    #[test]
    fn enemy_already_being_finished_gives_way() {
        let (mut world, shooter) = world_with_shooter(UnitKind::Infantry);
        let doomed = enemy(&mut world, 69, 60, UnitKind::Infantry);
        let other = enemy(&mut world, 50, 60, UnitKind::Infantry);
        let friend = world.create_unit(point(60, 64), UnitKind::Vehicle, Side::First);
        assert_eq!(choice(&world, shooter), Some(doomed));
        // Снаряда техники хватает на пехотинца.
        aim_at(&mut world, friend, doomed);
        assert_eq!(choice(&world, shooter), Some(other));
        // Ровно хватает: тоже добивание. На единицу меньше: уже нет.
        // Лишнее здоровье у обоих одинаковое, выгоду меняет только друг.
        for (health, expected) in [(60, other), (61, doomed)] {
            set_health(&mut world, doomed, health);
            set_health(&mut world, other, health);
            assert_eq!(choice(&world, shooter), Some(expected), "{health}");
        }
        set_health(&mut world, doomed, 40);
        set_health(&mut world, other, 40);

        // Пока друг ещё едет, цель ничья.
        let unit = world.units.get_mut(friend).expect("юнит есть");
        unit.path = vec![point(60, 70)];
        assert_eq!(choice(&world, shooter), Some(doomed));

        // Своего собственного выстрела юнит не уступает.
        let unit = world.units.get_mut(friend).expect("юнит есть");
        unit.path.clear();
        unit.state = UnitState::Moving;
        set_health(&mut world, doomed, 5);
        set_health(&mut world, other, 5);
        aim_at(&mut world, shooter, doomed);
        assert_eq!(choice(&world, shooter), Some(doomed));
    }

    #[test]
    fn current_target_is_left_only_for_a_much_better_one() {
        let (mut world, shooter) = world_with_shooter(UnitKind::Infantry);
        let current = enemy(&mut world, 70, 60, UnitKind::Infantry);
        let other = enemy(&mut world, 51, 60, UnitKind::Infantry);
        assert_eq!(choice(&world, shooter), Some(other));
        aim_at(&mut world, shooter, current);
        assert_eq!(choice(&world, shooter), Some(current));
        // Вдвое меньше здоровья: вдвое выгоднее.
        set_health(&mut world, other, 20);
        assert_eq!(choice(&world, shooter), Some(other));
    }

    #[test]
    fn every_unit_thinks_once_in_a_period_and_neighbours_at_different_ticks() {
        for start in [0, 7, 1000, u32::MAX - THINK_PERIOD_TICKS] {
            let mut thinking_ticks = Vec::new();
            for index in 0..THINK_PERIOD_TICKS {
                let id = UnitId {
                    index,
                    generation: 0,
                };
                let ticks: Vec<u32> = (start..start + THINK_PERIOD_TICKS)
                    .filter(|tick| is_thinking(Tick::from_raw(*tick), id))
                    .collect();
                assert_eq!(ticks.len(), 1);
                assert!(!thinking_ticks.contains(&ticks[0]));
                thinking_ticks.push(ticks[0]);
            }
        }
    }

    proptest! {
        /// Те же юниты, созданные в обратном порядке, выбирают тех же.
        /// Равных оценок нет: расстояния разные.
        #[test]
        fn choice_does_not_depend_on_unit_order(
            members in prop::collection::btree_map(
                0i32..60, (0i32..1000, any::<bool>(), any::<bool>(), 1u32..40), 2..12,
            ),
        ) {
            let members: Vec<_> = members.into_iter().collect();
            let build = |order: &[usize]| {
                let mut world = flat_world();
                let mut ids = vec![None; members.len()];
                for &number in order {
                    let (x, (y, is_second, is_vehicle, health)) = members[number];
                    let side = if is_second { Side::Second } else { Side::First };
                    let kind = if is_vehicle { UnitKind::Vehicle } else { UnitKind::Infantry };
                    let at = Vec2Fixed::new(
                        Fixed::from_ratio(x * 997 + y, 997),
                        Fixed::from_ratio(y * y % 60_013, 1009),
                    );
                    let id = world.create_unit(at, kind, side);
                    set_health(&mut world, id, health);
                    ids[number] = Some(id);
                }
                let mut targets = Vec::new();
                for id in ids {
                    let target = choice(&world, id.expect("номер каждого юнита записан"));
                    targets.push(target.map(|id| world.units.get(id).expect("жив").position));
                }
                targets
            };
            let forward: Vec<usize> = (0..members.len()).collect();
            let backward: Vec<usize> = (0..members.len()).rev().collect();
            prop_assert_eq!(build(&forward), build(&backward));
        }
    }
}
