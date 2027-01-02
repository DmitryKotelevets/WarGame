//! Юнит, который долго не продвигается: упёршийся во врага
//! останавливается, застрявший среди своих пропускает точку пути.
//!
//! Стоящий враг не уступает дорогу (`enemy_hold.rs`), обходить его юниты
//! пока не умеют. Без этой системы упёршиеся давили бы на строй вечно
//! и налезали друг на друга. Поэтому юнит, который три секунды
//! не продвигается, а рядом стоит враг, бросает приказ и встаёт там,
//! где оказался.
//!
//! «Рядом», а не «вплотную»: до врага дотрагивается только передний ряд,
//! а задние упёрлись в передних, и встать должны все.
//!
//! Врага рядом нет: юнита держат свои. Бросать приказ незачем, очередь
//! к узкому проходу рассосётся сама. Но бывает затор, который не рассосётся:
//! двоим нужна одна точка у угла, они давят друг на друга, ни один до неё
//! не доходит, а следующую не видит. Поэтому застрявший выбрасывает
//! ближайшую промежуточную точку и едет к следующей; если она за углом,
//! обход запросит `lost_point.rs`. Проверять, видна ли следующая,
//! не нужно: замер показал, что тогда заторы остаются. Последняя точка
//! это место юнита, она не выбрасывается никогда.
//!
//! Если осталась только она, а рядом стоит свой, который держит позицию
//! (`stance.rs`), юнит тоже бросает приказ: такого не сдвинуть, и давить
//! на него пришлось бы вечно. Свои по групповому приказу не в счёт:
//! с ними юнит поменяется местами, и отряд достроится.
//!
//! Кто едет к врагу сам, без приказа (`pursuit.rs`), через те же три
//! секунды прекращает погоню, кто бы его ни держал. Место у него прежнее:
//! встань он здесь, с каждой погоней его пост сдвигался бы к врагу.
//!
//! Так же через три секунды отказывается от укрытия тот, кто до него
//! не дошёл (`take_cover.rs`). Дорога туда занимает меньше секунды,
//! значит, его держат. Встаёт он там, где оказался.
//!
//! Остановившийся выходит из группового приказа: иначе обмен местами
//! (`place_swap.rs`) тут же отдал бы ему чужой путь, и он поехал бы снова.
//!
//! Танк без гусеницы приказа не бросает: его не держат, он чинится.
//!
//! Для детерминизма: сначала решения для всех по одним и тем же
//! позициям, потом они применяются.

use crate::enemy_hold::{is_standing, stands_firm};
use crate::fixed::Fixed;
use crate::spatial_grid::SpatialGrid;
use crate::unit::{AttackReason, Unit, UnitId, UnitState};
use crate::unit_store::UnitStore;
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Сколько тиков без продвижения терпит юнит: три секунды. Больше, чем
/// нужно технике, чтобы развернуться на месте (две секунды) и тронуться.
pub const PATIENCE_TICKS: u32 = 90;

/// На сколько надо сместиться, чтобы это считалось продвижением. Меньше
/// метра юнит дёргается и в давке.
fn progress_distance() -> Fixed {
    Fixed::ONE
}

/// В каком радиусе ищется стоящий враг или свой, который держит позицию. Подобрано замером: при 10 и 15
/// толпа перед шеренгой успокаивается не раньше, чем при 6.
fn enemy_distance() -> Fixed {
    Fixed::from_int(6)
}

/// Как давно юнит не продвигается. Поле юнита (`Unit::progress`), входит
/// в хеш.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Progress {
    /// Откуда считается продвижение.
    pub from: Vec2Fixed,
    /// Сколько тиков подряд юнит едет, но не отъехал от `from` на метр.
    pub ticks: u32,
}

impl Progress {
    /// Отсчёт заново от точки `from`.
    pub fn starting_at(from: Vec2Fixed) -> Progress {
        Progress { from, ticks: 0 }
    }
}

/// Что делать юниту после этого тика.
enum Decision {
    /// Ехать или стоять как раньше, отсчёт теперь такой.
    Continue(Progress),
    /// Держат свои: выбросить ближайшую точку пути.
    SkipPoint,
    /// Держит враг или свой, который не уступит: бросить приказ.
    Stop,
    /// Бросить погоню, начатую без приказа. Место юнита в этой точке.
    EndChase(Vec2Fixed),
}

/// Система: считает тики без продвижения, останавливает упёршихся
/// во врага и снимает точку пути у застрявших среди своих.
/// В `World::step()` идёт после столкновений: они могли вернуть юнита
/// туда, откуда он выехал.
///
/// `grid` построена после движения. Столкновения с тех пор сдвинули юнитов
/// на доли метра, для поиска «рядом» это не важно.
pub fn stop_blocked_units(world: &mut World, grid: &SpatialGrid) {
    // Проход 1: только чтение.
    let mut decisions: Vec<(UnitId, Decision)> = Vec::new();
    for unit in world.units.iter() {
        decisions.push((unit.id, decide(&world.units, grid, unit)));
    }

    // Проход 2: применение.
    for (id, decision) in decisions {
        let unit = match world.units.get_mut(id) {
            Some(unit) => unit,
            None => panic!("stop_blocked_units: {id:?} was in the world a moment ago"),
        };
        match decision {
            Decision::Continue(progress) => unit.progress = progress,
            Decision::SkipPoint => {
                unit.path.remove(0);
                unit.progress = Progress::starting_at(unit.position);
            }
            Decision::Stop => {
                unit.stand_here();
                unit.group_order = None;
            }
            Decision::EndChase(post) => {
                unit.stand_here();
                unit.state = UnitState::Standing { post };
            }
        }
    }
}

/// Решение для одного юнита.
fn decide(units: &UnitStore, grid: &SpatialGrid, unit: &Unit) -> Decision {
    // Никуда не едет, не может или продвинулся: считать заново отсюда.
    let shift = (unit.position - unit.progress.from).length();
    if is_standing(unit) || shift > progress_distance() {
        return Decision::Continue(Progress::starting_at(unit.position));
    }
    let ticks = unit.progress.ticks + 1;
    if ticks < PATIENCE_TICKS {
        return Decision::Continue(Progress {
            from: unit.progress.from,
            ticks,
        });
    }
    if let UnitState::Attacking {
        reason: AttackReason::OnGuard { post },
        ..
    } = unit.state
    {
        return Decision::EndChase(post);
    }
    if let UnitState::TakingCover { .. } = unit.state {
        return Decision::Stop;
    }
    // Срок вышел. Поиск соседей недёшев, поэтому враг ищется только здесь.
    if is_enemy_standing_near(units, grid, unit) {
        return Decision::Stop;
    }
    if unit.path.len() >= 2 {
        return Decision::SkipPoint;
    }
    if is_other_group_holding_near(units, grid, unit) {
        return Decision::Stop;
    }
    // Осталась только последняя точка: ждать дальше, срок начинается
    // сначала.
    Decision::Continue(Progress::starting_at(unit.position))
}

/// Стоит ли рядом с юнитом враг.
fn is_enemy_standing_near(units: &UnitStore, grid: &SpatialGrid, unit: &Unit) -> bool {
    for id in grid.units_in_radius(unit.position, enemy_distance()) {
        let other = match units.get(id) {
            Some(other) => other,
            None => panic!("stop_blocked_units: {id:?} is not in the world: the grid is stale"),
        };
        if other.side != unit.side && is_standing(other) {
            return true;
        }
    }
    false
}

/// Стоит ли рядом с юнитом свой не из его группы, который держит позицию.
fn is_other_group_holding_near(units: &UnitStore, grid: &SpatialGrid, unit: &Unit) -> bool {
    for id in grid.units_in_radius(unit.position, enemy_distance()) {
        let other = match units.get(id) {
            Some(other) => other,
            None => panic!("stop_blocked_units: {id:?} is not in the world: the grid is stale"),
        };
        // Без номера приказ личный: двое таких не одна группа.
        let is_same_group = unit.group_order.is_some() && unit.group_order == other.group_order;
        // Сам юнит едет, поэтому себя он здесь не найдёт.
        if other.side == unit.side && !is_same_group && stands_firm(other, unit) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::Map;
    use crate::test_maps::{disable_chase, make_tough};
    use crate::unit::{Side, UnitKind};

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    /// Шеренга из 31 юнита через 2,5 м на x = 60 и группа 5 на 5, которой
    /// приказано ехать сквозь неё.
    fn world_with_a_line_and_a_group(
        line_side: Side,
        kind: UnitKind,
    ) -> (World, Vec<(UnitId, Vec2Fixed)>, Vec<UnitId>) {
        let mut world = World::new(0, Map::new(64, 64));
        make_tough(&mut world);
        let mut line = Vec::new();
        for number in 0..31 {
            let y = Fixed::from_ratio(53 + number * 5, 2);
            let at = Vec2Fixed::new(Fixed::from_int(60), y);
            line.push((world.create_unit(at, UnitKind::Infantry, line_side), at));
        }
        let mut group = Vec::new();
        for number in 0..25 {
            let x = Fixed::from_ratio(100 - (number / 5) * 5, 2);
            let y = Fixed::from_ratio(118 + (number % 5) * 5, 2);
            group.push(world.create_unit(Vec2Fixed::new(x, y), kind, Side::First));
        }
        world.schedule_command(
            world.tick,
            Command::MoveGroup {
                // Копия: команда забирает список себе, а тесту он нужен.
                units: group.clone(),
                target: point(100, 64),
            },
        );
        (world, line, group)
    }

    #[test]
    fn blocked_group_stops_in_front_of_the_line_and_does_not_break_it() {
        for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
            let (mut world, line, group) = world_with_a_line_and_a_group(Side::Second, kind);
            disable_chase(&mut world);
            for _ in 0..1200 {
                world.step();
            }
            for id in &group {
                let unit = unit(&world, *id);
                // Враг рядом, поэтому вставший уже целится в него. А кому врага
                // закрыли свои, тот стоит: погоня здесь отключена.
                assert!(
                    matches!(
                        unit.state,
                        UnitState::Attacking {
                            reason: AttackReason::OnGuard { .. },
                            ..
                        } | UnitState::Standing { .. }
                    ),
                    "{kind:?}: {:?}",
                    unit.state
                );
                assert!(unit.position.x < Fixed::from_int(60), "{kind:?} прошёл");
                assert_eq!(unit.group_order, None);
            }
            for (id, at) in &line {
                let shift = (unit(&world, *id).position - *at).length();
                assert!(shift < Fixed::from_ratio(1, 4), "{kind:?}: {shift:?}");
            }
        }
    }

    #[test]
    fn unit_without_enemies_around_never_gives_up() {
        // Юнит едет в точку, где вплотную стоят свои: продвижения нет,
        // но и врага нет.
        let mut world = World::new(0, Map::new(32, 32));
        let id = world.units.spawn(point(10, 10));
        let pinned = world.units.get_mut(id).expect("юнит только что создан");
        pinned.drive_along(vec![point(30, 10)]);
        for _ in 0..(PATIENCE_TICKS + 10) {
            let grid = SpatialGrid::build(&world.map, &world.units);
            stop_blocked_units(&mut world, &grid);
        }
        assert_eq!(unit(&world, id).state, UnitState::Moving);
        // Срок истёк один раз и начался сначала.
        assert_eq!(unit(&world, id).progress.ticks, 10);
    }

    #[test]
    fn patience_runs_out_exactly_on_time_and_only_next_to_a_standing_enemy() {
        // Стоит ли враг и на каком расстоянии; сдаётся ли юнит.
        for (enemy_stands, distance, gives_up) in
            [(true, 5, true), (true, 8, false), (false, 5, false)]
        {
            let mut world = World::new(0, Map::new(32, 32));
            let id = world.units.spawn(point(10, 10));
            let pinned = world.units.get_mut(id).expect("юнит только что создан");
            pinned.drive_along(vec![point(30, 10)]);
            let at = point(10 + distance, 10);
            let enemy = world.create_unit(at, UnitKind::Infantry, Side::Second);
            if !enemy_stands {
                let enemy = world.units.get_mut(enemy).expect("юнит только что создан");
                enemy.drive_along(vec![point(30, 30)]);
            }

            // Система зовётся отдельно: юнит не едет, продвижения нет.
            let grid = SpatialGrid::build(&world.map, &world.units);
            for _ in 1..PATIENCE_TICKS {
                stop_blocked_units(&mut world, &grid);
            }
            assert_eq!(unit(&world, id).state, UnitState::Moving);
            stop_blocked_units(&mut world, &grid);
            let is_standing = unit(&world, id).state
                == UnitState::Standing {
                    post: point(10, 10),
                };
            assert_eq!(is_standing, gives_up, "{enemy_stands} {distance}");
        }
    }

    #[test]
    fn hash_depends_on_the_progress() {
        let world_with = |from: Vec2Fixed, ticks: u32| {
            let mut world = World::new(0, Map::new(32, 32));
            let id = world.units.spawn(point(10, 10));
            let unit = world.units.get_mut(id).expect("юнит только что создан");
            unit.progress = Progress { from, ticks };
            world.hash()
        };
        let base = world_with(point(1, 2), 3);
        assert_ne!(base, world_with(point(2, 2), 3));
        assert_ne!(base, world_with(point(1, 1), 3));
        assert_ne!(base, world_with(point(1, 2), 4));
    }

    #[test]
    fn moving_a_metre_or_a_new_order_starts_the_count_again() {
        let mut world = World::new(0, Map::new(32, 32));
        let id = world.units.spawn(point(10, 10));
        world.create_unit(point(14, 10), UnitKind::Infantry, Side::Second);
        let pinned = world.units.get_mut(id).expect("юнит только что создан");
        pinned.drive_along(vec![point(30, 10)]);
        pinned.progress.ticks = 50;

        // Метр ровно ещё не продвижение, чуть больше уже да.
        let grid = SpatialGrid::build(&world.map, &world.units);
        world.units.get_mut(id).expect("юнит жив").position = point(10, 11);
        stop_blocked_units(&mut world, &grid);
        assert_eq!(unit(&world, id).progress.ticks, 51);
        let further = Vec2Fixed::new(Fixed::from_int(10), Fixed::from_ratio(45, 4));
        world.units.get_mut(id).expect("юнит жив").position = further;
        stop_blocked_units(&mut world, &grid);
        assert_eq!(unit(&world, id).progress, Progress::starting_at(further));

        let pinned = world.units.get_mut(id).expect("юнит жив");
        pinned.progress.ticks = 50;
        pinned.drive_along(vec![point(30, 12)]);
        assert_eq!(pinned.progress, Progress::starting_at(further));
    }
}
