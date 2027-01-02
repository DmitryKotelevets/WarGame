//! Атака: подъехать к врагу на дальность оружия и встать.
//!
//! Здесь юнит только занимает позицию. Башню к цели поворачивает
//! `turret.rs`, стреляет юнит в `firing.rs`. Корпус здесь поворачивает
//! лишь тот, у кого башни нет.
//! Два приказа:
//! - `Command::Attack`, «атакуй этого»: юнит едет за целью, куда бы она
//!   ни ушла, пока цель есть в мире.
//! - `Command::AttackMove`, «иди с атакой»: юнит едет к точке и встаёт,
//!   как только враг оказался на дальности. Врага, ушедшего с дальности,
//!   он не догоняет, а едет дальше.
//!
//! Стоящий без приказа атакует сам: берёт цель на дальности, а если таких
//! нет, подъезжает к врагу, но недалеко от своего поста (`pursuit.rs`).
//! Возвращающийся на пост отвечает врагу на дальности, но новую погоню
//! с дороги не начинает.
//!
//! Едущий по обычному приказу ради врага не останавливается и пути
//! не меняет: приказ важнее инициативы. Но если у него есть башня, он бьёт
//! врагов на дальности по дороге (`Unit::passing_target`).
//!
//! Режим `Stance::HoldFire` отменяет всякую инициативу: юнит сам цель
//! не берёт, а взятую самостоятельно бросает сразу, не дожидаясь
//! обдумывания. Приказ `Command::Attack` он выполняет.
//!
//! Кого атаковать, если цель не названа приказом, решает
//! `target_choice.rs`, раз в несколько тиков. Поворот к цели и погоня
//! идут каждый тик.
//!
//! У навесного оружия есть наименьшая дальность: кто ближе, тот не цель.
//! По приказу `Attack` юнит поворачивается и к такому врагу, но молчит
//! и ждёт, пока тот отойдёт. Сам он не отъезжает.
//!
//! Дальность меряется между центрами по прямой. Врага за стеной прямое
//! оружие не достаёт (`line_of_fire.rs`): сам юнит его целью не берёт,
//! а по приказу `Attack` едет к нему, пока не увидит. Так же мешает
//! стоящий свой (`friends_in_line.rs`): юнит едет, пока тот не перестанет
//! закрывать врага. Гаубица из-за своих не едет, а стоит и ждёт: им опасно
//! место взрыва, а оно от переезда не изменится.
//!
//! Цель хранится номером (`UnitId`), а не ссылкой: погибшего хранилище
//! просто не найдёт. Чтобы понять, где цель, юнит смотрит на неё каждый
//! тик, а путь заново ищет, только когда она отошла от его конца
//! на `repath_distance`.
//!
//! Для детерминизма: сначала решения для всех по позициям начала тика,
//! потом они применяются.

use crate::fixed::Fixed;
use crate::friends_in_line::{Friends, is_shot_clear_of_friends};
use crate::game_data::{GameData, WeaponStats};
use crate::line_of_fire::can_fire_at;
use crate::path_queue::PathRequest;
use crate::pursuit::{Pursuit, choose_pursuit, stop_distance};
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::straight_way::is_straight_way_clear;
use crate::target_choice::{aimed_damage, choose_target, is_thinking};
use crate::turning::turn_towards;
use crate::unit::{AttackReason, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use crate::wreck::nearest_free_point;

/// На сколько цель должна отойти от конца пути, чтобы искать новый.
/// Намного меньше дальности оружия: юнит встанет раньше, чем доедет
/// до устаревшей точки.
fn repath_distance() -> Fixed {
    Fixed::from_int(4)
}

/// Что решено для одного юнита в этом тике.
enum Decision {
    /// Цель на дальности: стоять и целиться.
    Aim {
        target: UnitId,
        reason: AttackReason,
    },
    /// Цель далеко, за стеной или за стоящим своим: ехать к этой точке, состояние прежнее.
    Chase(Vec2Fixed),
    /// Ехать к врагу самому, без приказа, по прямой.
    Pursue { pursuit: Pursuit, post: Vec2Fixed },
    /// Врагов на дальности больше нет: ехать дальше к точке приказа.
    Resume(Vec2Fixed),
    /// Врагов больше нет: просто стоять, место юнита в `post`. Если он
    /// не там, туда его отправит `post_return.rs`.
    Calm { post: Vec2Fixed },
    /// Атаковать некого или нечем: встать здесь.
    Stand,
}

/// Система: ведёт атакующих и замечает врагов у идущих с атакой.
/// В `World::step()` идёт после команд и перед запросами пути: запрос
/// этого тика очередь успевает обслужить в этом же тике, и техника
/// не теряет скорость.
///
/// `grid` должна быть построена из нынешних позиций юнитов.
pub fn update_attacks(world: &mut World, grid: &SpatialGrid) {
    clear_passing_targets(world);

    // Проход 1: только чтение.
    let waiting = world.path_queue.waiting_units();
    let aimed = aimed_damage(world);
    let mut decisions: Vec<(UnitId, Decision)> = Vec::new();
    let mut passing_targets: Vec<(UnitId, Option<UnitId>)> = Vec::new();
    for unit in world.units.iter() {
        let is_waiting = waiting.contains(&unit.id);
        if let Some(decision) = decide(world, grid, &aimed, unit, is_waiting) {
            decisions.push((unit.id, decision));
        }
        if may_fire_on_the_move(&world.game_data, unit) && is_thinking(world.tick, unit.id) {
            passing_targets.push((unit.id, choose_target(world, grid, &aimed, unit)));
        }
    }

    // Проход 2: решения применяются.
    for (id, decision) in decisions {
        apply(world, id, decision);
    }
    for (id, target) in passing_targets {
        match world.units.get_mut(id) {
            Some(unit) => unit.passing_target = target,
            None => panic!("update_attacks: {id:?} was in the world a moment ago"),
        }
    }
}

/// Вправе ли юнит сейчас стрелять по дороге: едет по обычному приказу,
/// есть башня, огонь открывать разрешено.
fn may_fire_on_the_move(game_data: &GameData, unit: &Unit) -> bool {
    let is_moving = match unit.state {
        UnitState::Moving => true,
        UnitState::Standing { .. }
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. }
        | UnitState::AttackMoving
        | UnitState::Attacking { .. } => false,
    };
    is_moving && may_open_fire(unit.stance) && game_data.unit_stats(unit.kind).turret.is_some()
}

/// Убирает цели у тех, кто по дороге не стреляет. Причин много: другой
/// приказ, режим «не стрелять», правка параметров без башни. Поэтому это
/// сделано в одном месте, а не там, где каждая из них возникает.
fn clear_passing_targets(world: &mut World) {
    for unit in world.units.iter_mut() {
        if !may_fire_on_the_move(&world.game_data, unit) {
            unit.passing_target = None;
        }
    }
}

/// Разрешает ли режим стрелять без приказа.
fn may_open_fire(stance: Stance) -> bool {
    match stance {
        Stance::Defensive | Stance::HoldPosition | Stance::Aggressive => true,
        Stance::HoldFire => false,
    }
}

/// Решение для одного юнита; `None`: оставить всё как есть.
fn decide(
    world: &World,
    grid: &SpatialGrid,
    aimed: &[u64],
    unit: &Unit,
    is_waiting: bool,
) -> Option<Decision> {
    let may_open_fire = may_open_fire(unit.stance);
    match unit.state {
        // Стрельбу на ходу ведёт `update_attacks`: пути она не меняет.
        UnitState::Moving => None,
        // Сначала укрытие, потом стрельба.
        UnitState::TakingCover { .. } => None,
        UnitState::Returning { post } => {
            if !may_open_fire || !is_thinking(world.tick, unit.id) {
                return None;
            }
            let target = choose_target(world, grid, aimed, unit)?;
            let reason = AttackReason::OnGuard { post };
            Some(Decision::Aim { target, reason })
        }
        UnitState::Standing { post } => {
            if !may_open_fire || !is_thinking(world.tick, unit.id) {
                return None;
            }
            choose_on_guard(world, grid, aimed, unit, post)
        }
        UnitState::AttackMoving => {
            if !may_open_fire || !is_thinking(world.tick, unit.id) {
                return None;
            }
            // Пока путь ищется, конца пути нет, и запомнить, куда ехать
            // после боя, нечего: юнит осмотрится, когда тронется.
            let goal = unit.destination()?;
            let target = choose_target(world, grid, aimed, unit)?;
            let reason = AttackReason::OnTheMove { goal };
            Some(Decision::Aim { target, reason })
        }
        UnitState::Attacking { target, reason } => {
            let when_calm = match reason {
                AttackReason::Ordered => {
                    let weapon = world.game_data.weapon_of(unit.kind);
                    let (enemy, weapon) = match (world.units.get(target), weapon) {
                        (Some(enemy), Some(weapon)) => (enemy, weapon),
                        (None, _) | (_, None) => return Some(Decision::Stand),
                    };
                    return decide_chase(world, grid, unit, enemy, weapon, is_waiting);
                }
                AttackReason::OnTheMove { goal } => Decision::Resume(goal),
                AttackReason::OnGuard { post } => {
                    let calm = Decision::Calm { post };
                    if !may_open_fire {
                        return Some(calm);
                    }
                    if is_thinking(world.tick, unit.id) {
                        return match choose_on_guard(world, grid, aimed, unit, post) {
                            Some(decision) => Some(decision),
                            None => Some(calm),
                        };
                    }
                    return continue_on_guard(world, grid, unit, target, post);
                }
            };
            if !may_open_fire {
                return Some(when_calm);
            }
            if is_thinking(world.tick, unit.id) {
                return match choose_target(world, grid, aimed, unit) {
                    Some(target) => Some(Decision::Aim { target, reason }),
                    None => Some(when_calm),
                };
            }
            keep_aiming(world, target, reason)
        }
    }
}

/// До следующего обдумывания юнит поворачивается за прежней целью, даже
/// если она ушла с дальности. Цели уже нет: он просто ждёт.
fn keep_aiming(world: &World, target: UnitId, reason: AttackReason) -> Option<Decision> {
    if world.units.get(target).is_some() {
        Some(Decision::Aim { target, reason })
    } else {
        None
    }
}

/// Обдумывание юнита без приказа: стрелять с места, ехать к врагу
/// или, если это `None`, ничего не делать.
fn choose_on_guard(
    world: &World,
    grid: &SpatialGrid,
    aimed: &[u64],
    unit: &Unit,
    post: Vec2Fixed,
) -> Option<Decision> {
    let reason = AttackReason::OnGuard { post };
    let in_range = choose_target(world, grid, aimed, unit);
    if let Some(target) = in_range
        && (unit.path.is_empty() || is_close_enough_to_stop(world, grid, unit, target))
    {
        return Some(Decision::Aim { target, reason });
    }
    if let Some(pursuit) = choose_pursuit(world, grid, unit, post) {
        return Some(Decision::Pursue { pursuit, post });
    }
    // Подъехать ближе нельзя, но с этого места он достаёт.
    in_range.map(|target| Decision::Aim { target, reason })
}

/// Юнит без приказа между обдумываниями: стоящий целится, едущий к врагу
/// смотрит, не пора ли встать.
fn continue_on_guard(
    world: &World,
    grid: &SpatialGrid,
    unit: &Unit,
    target: UnitId,
    post: Vec2Fixed,
) -> Option<Decision> {
    let reason = AttackReason::OnGuard { post };
    let end = match unit.destination() {
        Some(end) => end,
        None => return keep_aiming(world, target, reason),
    };
    // Дорогу закрыл остов, или юнита столкнули за угол. Обход искать
    // нельзя (почему, сказано в `pursuit.rs`), поэтому погоня кончается
    // здесь, раньше, чем обход запросит `lost_point.rs`.
    if !is_straight_way_clear(&world.map, unit.position, end) {
        return Some(Decision::Calm { post });
    }
    if world.units.get(target).is_some() && is_close_enough_to_stop(world, grid, unit, target) {
        return Some(Decision::Aim { target, reason });
    }
    None
}

/// Подъехал ли юнит к живой цели так, что пора встать и стрелять.
fn is_close_enough_to_stop(world: &World, grid: &SpatialGrid, unit: &Unit, target: UnitId) -> bool {
    match (
        world.units.get(target),
        world.game_data.weapon_of(unit.kind),
    ) {
        (Some(target), Some(weapon)) => {
            (target.position - unit.position).length() <= stop_distance(weapon.range)
                && is_good_place(world, grid, unit, weapon, target.position)
        }
        // Оружие могла убрать правка параметров посреди погони.
        (_, None) => false,
        (None, Some(_)) => panic!("is_close_enough_to_stop: {target:?} is not in the world"),
    }
}

/// Стоит ли стрелять отсюда по цели в `to`, если дальности хватает. Если нет,
/// ехать дальше полезно: за стеной или за спиной своего место плохое.
fn is_good_place(
    world: &World,
    grid: &SpatialGrid,
    unit: &Unit,
    weapon: &WeaponStats,
    to: Vec2Fixed,
) -> bool {
    if !can_fire_at(&world.map, weapon, unit.position, to) {
        return false;
    }
    weapon.lob.is_some()
        || is_shot_clear_of_friends(world, grid, unit, weapon, to, Friends::Standing)
}

/// Решение для юнита, которому приказано атаковать именно `enemy`.
fn decide_chase(
    world: &World,
    grid: &SpatialGrid,
    unit: &Unit,
    enemy: &Unit,
    weapon: &WeaponStats,
    is_waiting: bool,
) -> Option<Decision> {
    let is_chasing = is_waiting || !unit.path.is_empty();
    let stop_distance = if is_chasing {
        stop_distance(weapon.range)
    } else {
        weapon.range
    };
    if (enemy.position - unit.position).length() <= stop_distance
        && is_good_place(world, grid, unit, weapon, enemy.position)
    {
        return Some(Decision::Aim {
            target: enemy.id,
            reason: AttackReason::Ordered,
        });
    }
    if is_waiting {
        return None;
    }
    // К врагу у стены вплотную не подъехать, а внутрь стены пути нет:
    // враг стоит там, если остов появился прямо под ним.
    let point = nearest_free_point(&world.map, enemy.position);
    match unit.destination() {
        Some(end) if (end - point).length() <= repath_distance() => None,
        Some(_) | None => Some(Decision::Chase(point)),
    }
}

fn apply(world: &mut World, id: UnitId, decision: Decision) {
    // Позиция цели нужна до того, как юнит откроется для записи.
    let target_position = match &decision {
        Decision::Aim { target, .. } => match world.units.get(*target) {
            Some(target) => Some(target.position),
            None => panic!("update_attacks: target {target:?} was in the world a moment ago"),
        },
        Decision::Chase(_)
        | Decision::Pursue { .. }
        | Decision::Resume(_)
        | Decision::Calm { .. }
        | Decision::Stand => None,
    };
    let unit = match world.units.get_mut(id) {
        Some(unit) => unit,
        None => panic!("update_attacks: {id:?} was in the world a moment ago"),
    };
    // Что бы ни было решено, прежний путь больше не нужен.
    unit.path.clear();
    match decision {
        Decision::Aim { target, reason } => {
            world.path_queue.forget_unit(id);
            unit.speed = Fixed::ZERO;
            unit.state = UnitState::Attacking { target, reason };
            let to_target = target_position.map(|target| target - unit.position);
            let stats = world.game_data.unit_stats(unit.kind);
            // У юнитов в одной точке направления нет: курс прежний.
            // Без гусеницы корпус не повернуть (`modules.rs`).
            if stats.turret.is_none()
                && unit.can_drive()
                && let Some(direction) = to_target.and_then(Vec2Fixed::normalize)
            {
                unit.heading = turn_towards(unit.heading, direction, stats.turning);
            }
        }
        Decision::Chase(target) => world.path_queue.add(PathRequest {
            unit: id,
            target,
            after: Vec::new(),
        }),
        Decision::Pursue { pursuit, post } => {
            unit.path = vec![pursuit.point];
            unit.state = UnitState::Attacking {
                target: pursuit.target,
                reason: AttackReason::OnGuard { post },
            };
        }
        Decision::Resume(target) => {
            unit.state = UnitState::AttackMoving;
            world.path_queue.add(PathRequest {
                unit: id,
                target,
                after: Vec::new(),
            });
        }
        Decision::Calm { post } => unit.state = UnitState::Standing { post },
        Decision::Stand => {
            world.path_queue.forget_unit(id);
            unit.stand_here();
        }
    }
}

/// Применяет приказ `Command::Attack`.
pub fn order_attack(world: &mut World, units: &[UnitId], target: UnitId) {
    let target_side = match world.units.get(target) {
        Some(target) => target.side,
        // Цель погибла между приказом и его тиком: обычный случай.
        None => return,
    };
    for &id in units {
        let unit = match world.units.get_mut(id) {
            Some(unit) => unit,
            None => continue,
        };
        // Своих не атакуют; себя тоже: сторона та же.
        let is_armed = world.game_data.weapon_of(unit.kind).is_some();
        if unit.side == target_side || !is_armed {
            continue;
        }
        // Как у приказа ехать: прежний путь и прежний запрос отменяются.
        // Нужен ли новый путь, в этом же тике решит `update_attacks`.
        unit.drive_along(Vec::new());
        unit.group_order = None;
        unit.facing = None;
        unit.state = UnitState::Attacking {
            target,
            reason: AttackReason::Ordered,
        };
        world.path_queue.forget_unit(id);
    }
}

/// Дальность оружия вида `kind`. `None`: вид безоружен.
pub fn weapon_range(world: &World, kind: UnitKind) -> Option<Fixed> {
    world.game_data.weapon_of(kind).map(|weapon| weapon.range)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::Map;
    use crate::target_choice::THINK_PERIOD_TICKS;
    use crate::test_maps::{disable_chase, make_tough};
    use crate::unit::Side;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn flat_world() -> World {
        World::new(0, Map::new(64, 64))
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    fn spawn(world: &mut World, x: i32, y: i32, kind: UnitKind, side: Side) -> UnitId {
        world.create_unit(point(x, y), kind, side)
    }

    fn order(world: &mut World, command: Command) {
        world.schedule_command(world.tick, command);
    }

    fn steps(world: &mut World, count: u32) {
        for _ in 0..count {
            world.step();
        }
    }

    fn distance(world: &World, first: UnitId, second: UnitId) -> Fixed {
        (unit(world, first).position - unit(world, second).position).length()
    }

    /// Дальность оружия вида в образцовых параметрах.
    fn range(world: &World, kind: UnitKind) -> Fixed {
        weapon_range(world, kind).expect("образцовые виды вооружены")
    }

    #[test]
    fn attacker_drives_into_range_stops_and_faces_the_target() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let mut world = flat_world();
            disable_chase(&mut world);
            make_tough(&mut world);
            let attacker = spawn(&mut world, 10, 10, kind, Side::First);
            let target = spawn(&mut world, 90, 40, UnitKind::Infantry, Side::Second);
            order(
                &mut world,
                Command::Attack {
                    units: vec![attacker],
                    target,
                },
            );
            steps(&mut world, 600);

            let attacking = UnitState::Attacking {
                target,
                reason: AttackReason::Ordered,
            };
            assert_eq!(unit(&world, attacker).state, attacking);
            assert!(unit(&world, attacker).path.is_empty());
            assert_eq!(unit(&world, attacker).speed, Fixed::ZERO);
            let gap = distance(&world, attacker, target);
            let range = range(&world, kind);
            assert!(gap <= range, "{kind:?}: {gap:?}");
            // Встал, как только подъехал, а не вплотную.
            assert!(gap > range * Fixed::from_ratio(4, 5), "{kind:?}: {gap:?}");
            let to_target = (unit(&world, target).position - unit(&world, attacker).position)
                .normalize()
                .expect("юниты в разных точках");
            let cosine = unit(&world, attacker).heading.dot(to_target);
            assert!(cosine > Fixed::from_ratio(999, 1000), "{kind:?}");
        }
    }

    #[test]
    fn attacker_in_range_only_turns() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 40, 40, UnitKind::Vehicle, Side::First);
        // За спиной: новый юнит смотрит в +x.
        let target = spawn(&mut world, 20, 40, UnitKind::Infantry, Side::Second);
        // Убитая цель отпустила бы башню обратно.
        make_tough(&mut world);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 10);
        assert_eq!(unit(&world, attacker).position, point(40, 40));
        let aim = unit(&world, attacker).aim;
        assert_ne!(aim, point(1, 0));
        assert_ne!(aim, point(-1, 0));
        steps(&mut world, 60);
        assert_eq!(unit(&world, attacker).aim, point(-1, 0));
        // Поворачивается только башня.
        assert_eq!(unit(&world, attacker).heading, point(1, 0));
        assert_eq!(unit(&world, attacker).position, point(40, 40));
    }

    #[test]
    fn attacker_follows_a_target_that_drives_away() {
        let mut world = flat_world();
        disable_chase(&mut world);
        make_tough(&mut world);
        let attacker = spawn(&mut world, 10, 10, UnitKind::Vehicle, Side::First);
        let target = spawn(&mut world, 30, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        let away = Command::MoveTo {
            unit: target,
            target: point(120, 100),
        };
        order(&mut world, away);
        steps(&mut world, 1000);
        assert_eq!(unit(&world, target).position, point(120, 100));
        assert!(distance(&world, attacker, target) <= range(&world, UnitKind::Vehicle));
        assert!(unit(&world, attacker).path.is_empty());
    }

    #[test]
    fn attacker_stands_when_the_target_is_gone() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 100, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 40);
        assert!(!unit(&world, attacker).path.is_empty());
        world.units.mark_for_removal(target);
        steps(&mut world, 2);
        let here = unit(&world, attacker).position;
        assert_eq!(
            unit(&world, attacker).state,
            UnitState::Standing { post: here }
        );
        assert!(unit(&world, attacker).path.is_empty());
    }

    #[test]
    fn order_to_attack_a_friend_oneself_or_the_dead_changes_nothing() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let friend = spawn(&mut world, 90, 10, UnitKind::Infantry, Side::First);
        let dead = UnitId {
            index: 77,
            generation: 0,
        };
        for target in [attacker, friend, dead] {
            order(
                &mut world,
                Command::Attack {
                    units: vec![attacker],
                    target,
                },
            );
            steps(&mut world, 2);
            assert_eq!(
                unit(&world, attacker).state,
                UnitState::Standing {
                    post: point(10, 10)
                }
            );
        }
    }

    #[test]
    fn unarmed_unit_does_not_attack_and_attack_move_is_a_plain_move() {
        let mut world = flat_world();
        world.game_data.infantry.weapon = None;
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 30, 20, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 1);
        let post = point(10, 10);
        assert_eq!(unit(&world, attacker).state, UnitState::Standing { post });

        order(
            &mut world,
            Command::AttackMove {
                units: vec![attacker],
                target: point(60, 10),
            },
        );
        steps(&mut world, 300);
        assert_eq!(unit(&world, attacker).position, point(60, 10));
    }

    #[test]
    fn target_behind_a_solid_wall_is_given_up() {
        let mut map = Map::new(64, 64);
        for y in 0..64 {
            map.set_passable(crate::map::CellCoord { x: 32, y }, false);
        }
        let mut world = World::new(0, map);
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 110, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 5);
        let post = point(10, 10);
        assert_eq!(unit(&world, attacker).state, UnitState::Standing { post });
    }

    #[test]
    fn attack_move_without_enemies_arrives_like_a_plain_move() {
        let mut plain = flat_world();
        let mut attacking = flat_world();
        let mut ids = Vec::new();
        for number in 0..5 {
            for world in [&mut plain, &mut attacking] {
                let kind = UnitKind::Vehicle;
                ids.push(spawn(world, 10, 10 + number * 4, kind, Side::First));
            }
        }
        // Номера в обоих мирах одинаковые, каждый попал в список дважды.
        ids.dedup();
        let units = ids;
        let target = point(80, 60);
        order(
            &mut plain,
            Command::MoveGroup {
                units: units.clone(),
                target,
            },
        );
        order(
            &mut attacking,
            Command::AttackMove {
                units: units.clone(),
                target,
            },
        );
        for _ in 0..600 {
            plain.step();
            attacking.step();
            for id in &units {
                assert_eq!(unit(&plain, *id).position, unit(&attacking, *id).position);
            }
        }
        for id in &units {
            assert!(matches!(
                unit(&attacking, *id).state,
                UnitState::Standing { .. }
            ));
        }
    }

    #[test]
    fn attack_move_stops_at_the_enemy_and_goes_on_when_it_is_gone() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let enemy = spawn(&mut world, 60, 14, UnitKind::Infantry, Side::Second);
        let goal = point(110, 10);
        order(
            &mut world,
            Command::AttackMove {
                units: vec![attacker],
                target: goal,
            },
        );
        steps(&mut world, 20);
        assert_eq!(unit(&world, attacker).state, UnitState::AttackMoving);
        steps(&mut world, 280);
        let engaged = UnitState::Attacking {
            target: enemy,
            reason: AttackReason::OnTheMove { goal },
        };
        assert_eq!(unit(&world, attacker).state, engaged);
        let gap = distance(&world, attacker, enemy);
        let range = range(&world, UnitKind::Infantry);
        assert!(gap <= range && gap > range - Fixed::from_int(3), "{gap:?}");

        world.units.mark_for_removal(enemy);
        steps(&mut world, 600);
        assert_eq!(unit(&world, attacker).position, goal);
        assert_eq!(
            unit(&world, attacker).state,
            UnitState::Standing { post: goal }
        );
    }

    #[test]
    fn attack_move_does_not_chase_but_takes_the_next_enemy_in_range() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let near = spawn(&mut world, 30, 10, UnitKind::Infantry, Side::Second);
        let far = spawn(&mut world, 10, 35, UnitKind::Infantry, Side::Second);
        let goal = point(10, 120);
        order(
            &mut world,
            Command::AttackMove {
                units: vec![attacker],
                target: goal,
            },
        );
        steps(&mut world, 12);
        let state = |target| UnitState::Attacking {
            target,
            reason: AttackReason::OnTheMove { goal },
        };
        assert_eq!(unit(&world, attacker).state, state(near));
        let here = unit(&world, attacker).position;

        let leave = Command::MoveTo {
            unit: near,
            target: point(120, 10),
        };
        order(&mut world, leave);
        steps(&mut world, 200);
        assert_eq!(unit(&world, attacker).state, state(far));
        assert_eq!(unit(&world, attacker).position, here);

        // Ушёл и второй: юнит едет дальше.
        let leave = Command::MoveTo {
            unit: far,
            target: point(120, 35),
        };
        order(&mut world, leave);
        steps(&mut world, 700);
        assert_eq!(unit(&world, attacker).position, goal);
    }

    #[test]
    fn standing_unit_notices_an_enemy_turns_but_stays_and_calms_down() {
        let mut world = flat_world();
        let guard = spawn(&mut world, 40, 40, UnitKind::Vehicle, Side::First);
        let enemy = spawn(&mut world, 10, 40, UnitKind::Infantry, Side::Second);
        let post = point(40, 40);
        steps(&mut world, THINK_PERIOD_TICKS);
        let reason = AttackReason::OnGuard { post };
        let attacking = UnitState::Attacking {
            target: enemy,
            reason,
        };
        assert_eq!(unit(&world, guard).state, attacking);
        steps(&mut world, 60);
        assert_eq!(unit(&world, guard).aim, point(-1, 0));
        assert_eq!(unit(&world, guard).heading, point(1, 0));

        let leave = Command::MoveTo {
            unit: enemy,
            target: point(10, 120),
        };
        order(&mut world, leave);
        steps(&mut world, 300);
        assert_eq!(unit(&world, guard).state, UnitState::Standing { post });
        assert_eq!(unit(&world, guard).position, post);
    }

    #[test]
    fn guard_pushed_off_its_post_returns_after_the_fight() {
        let mut world = flat_world();
        disable_chase(&mut world);
        let guard = spawn(&mut world, 43, 40, UnitKind::Infantry, Side::First);
        let enemy = spawn(&mut world, 10, 40, UnitKind::Infantry, Side::Second);
        let post = point(40, 40);
        world.units.get_mut(guard).expect("юнит есть").state = UnitState::Attacking {
            target: enemy,
            reason: AttackReason::OnGuard { post },
        };
        world.units.mark_for_removal(enemy);
        steps(&mut world, 100);
        assert_eq!(unit(&world, guard).position, post);
        assert_eq!(unit(&world, guard).state, UnitState::Standing { post });
    }

    #[test]
    fn ordered_target_is_kept_even_when_there_is_a_better_one() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 40, 40, UnitKind::Infantry, Side::First);
        let ordered = spawn(&mut world, 65, 40, UnitKind::Vehicle, Side::Second);
        spawn(&mut world, 45, 40, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target: ordered,
            },
        );
        for _ in 0..(3 * THINK_PERIOD_TICKS) {
            world.step();
            let attacking = UnitState::Attacking {
                target: ordered,
                reason: AttackReason::Ordered,
            };
            assert_eq!(unit(&world, attacker).state, attacking);
        }
    }

    #[test]
    fn unit_under_a_plain_order_passes_enemies_by() {
        let mut world = flat_world();
        let mover = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        spawn(&mut world, 40, 20, UnitKind::Infantry, Side::Second);
        let go = Command::MoveTo {
            unit: mover,
            target: point(100, 10),
        };
        order(&mut world, go);
        for _ in 0..340 {
            world.step();
            assert_eq!(unit(&world, mover).state, UnitState::Moving);
        }
        steps(&mut world, 100);
        assert_eq!(unit(&world, mover).position, point(100, 10));
    }

    #[test]
    fn lost_target_is_replaced_at_the_next_thought() {
        let mut world = flat_world();
        let guard = spawn(&mut world, 40, 40, UnitKind::Infantry, Side::First);
        let near = spawn(&mut world, 45, 40, UnitKind::Infantry, Side::Second);
        let far = spawn(&mut world, 60, 40, UnitKind::Infantry, Side::Second);
        let target = |world: &World| match unit(world, guard).state {
            UnitState::Attacking { target, .. } => target,
            other => panic!("ожидалась атака, а не {other:?}"),
        };
        steps(&mut world, THINK_PERIOD_TICKS);
        assert_eq!(target(&world), near);
        world.units.mark_for_removal(near);
        steps(&mut world, THINK_PERIOD_TICKS + 1);
        assert_eq!(target(&world), far);
    }

    #[test]
    fn new_order_replaces_the_attack() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 100, 10, UnitKind::Infantry, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 30);
        let back = Command::MoveTo {
            unit: attacker,
            target: point(10, 40),
        };
        order(&mut world, back);
        steps(&mut world, 300);
        assert_eq!(
            unit(&world, attacker).state,
            UnitState::Standing {
                post: point(10, 40)
            }
        );
    }

    #[test]
    fn attack_order_cancels_the_waiting_path_request() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 20, 10, UnitKind::Infantry, Side::Second);
        world.path_queue.add(PathRequest {
            unit: attacker,
            target: point(100, 100),
            after: Vec::new(),
        });
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        steps(&mut world, 5);
        assert!(world.path_queue.is_empty());
        assert_eq!(unit(&world, attacker).position, point(10, 10));
    }

    #[test]
    fn aiming_unit_forgets_its_path_request() {
        // Цель подошла сама, пока погоня ждала путь.
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 20, 10, UnitKind::Infantry, Side::Second);
        let unit = world
            .units
            .get_mut(attacker)
            .expect("юнит только что создан");
        unit.state = UnitState::Attacking {
            target,
            reason: AttackReason::Ordered,
        };
        world.path_queue.add(PathRequest {
            unit: attacker,
            target: point(100, 100),
            after: Vec::new(),
        });
        let grid = SpatialGrid::build(&world.map, &world.units);
        update_attacks(&mut world, &grid);
        assert!(world.path_queue.is_empty());
    }

    #[test]
    fn aiming_unit_stops_at_once() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Vehicle, Side::First);
        let target = spawn(&mut world, 20, 10, UnitKind::Infantry, Side::Second);
        let unit = world
            .units
            .get_mut(attacker)
            .expect("юнит только что создан");
        unit.drive_along(vec![point(100, 10)]);
        unit.speed = Fixed::ONE;
        unit.state = UnitState::Attacking {
            target,
            reason: AttackReason::Ordered,
        };
        let grid = SpatialGrid::build(&world.map, &world.units);
        update_attacks(&mut world, &grid);
        assert!(unit_is_still(&world, attacker));
    }

    fn unit_is_still(world: &World, id: UnitId) -> bool {
        unit(world, id).path.is_empty() && unit(world, id).speed == Fixed::ZERO
    }

    #[test]
    fn unarmed_unit_on_its_way_ignores_the_attack_order() {
        let mut world = flat_world();
        world.game_data.infantry.weapon = None;
        let unarmed = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 10, 60, UnitKind::Infantry, Side::Second);
        let go = Command::MoveTo {
            unit: unarmed,
            target: point(60, 10),
        };
        order(&mut world, go);
        steps(&mut world, 20);
        order(
            &mut world,
            Command::Attack {
                units: vec![unarmed],
                target,
            },
        );
        steps(&mut world, 5);
        assert_eq!(unit(&world, unarmed).state, UnitState::Moving);
        assert_eq!(unit(&world, unarmed).destination(), Some(point(60, 10)));
    }

    #[test]
    fn chasing_unit_keeps_its_path_close_to_the_target() {
        let mut world = flat_world();
        let attacker = spawn(&mut world, 10, 10, UnitKind::Infantry, Side::First);
        let target = spawn(&mut world, 100, 10, UnitKind::Vehicle, Side::Second);
        order(
            &mut world,
            Command::Attack {
                units: vec![attacker],
                target,
            },
        );
        let away = Command::MoveTo {
            unit: target,
            target: point(100, 100),
        };
        order(&mut world, away);
        for _ in 0..200 {
            world.step();
            let end = match unit(&world, attacker).destination() {
                Some(end) => end,
                None => continue,
            };
            let gap = (end - unit(&world, target).position).length();
            // Цель за тик после решения успевает отъехать ещё немного.
            assert!(gap <= repath_distance() + Fixed::ONE, "{gap:?}");
        }
    }
}
