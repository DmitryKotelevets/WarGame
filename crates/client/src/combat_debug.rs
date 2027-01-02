//! Отладочные слои боя: линии целей, радиусы и состояние над юнитом.
//!
//! Отвечают глазами на три вопроса: в кого юнит целится, почему
//! не стреляет и почему поехал или не поехал. Слои включаются клавишами
//! `L`, `C` и `U` (`debug_draw.rs`), при запуске все выключены.
//!
//! - Линия цели лежит на земле, у цели стоит стрелка: когда двое целятся
//!   друг в друга, линии совпадают, а стрелки видны обе. Цвет говорит,
//!   почему юнит атакует. Летит ли по этой линии снаряд, она не говорит.
//! - Круг дальности стоит вокруг юнита, круг погони вокруг его поста:
//!   предел отсчитывается от поста (`sim::pursuit`).
//! - Подпись над юнитом рисует egui (решение № 33): буквы одного размера
//!   на любом отдалении камеры. Рисуются они под отладочными окнами.
//!
//! Линии видны у всех юнитов. Круги и подписи только у выделенных, а если
//! никто не выделен, то у всех: на сотнях юнитов они сливаются.
//!
//! Что нарисовать, решают обычные функции, их проверяют тесты. Системы
//! только выводят готовое.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use sim::TICKS_PER_SECOND;
use sim::fixed::Fixed as SimFixed;
use sim::map::Map;
use sim::pursuit::chase_limit;
use sim::stance::Stance;
use sim::unit::{AttackReason, Unit, UnitId, UnitState};
use sim::vec2::Vec2Fixed;
use sim::world::World as SimulationWorld;

use crate::camera::CameraRig;
use crate::debug_draw::{DebugDraw, lifted_point, path_line};
use crate::ground_height::ring_on_ground;
use crate::inspector::{stance_words, state_text};
use crate::selection::Selection;
use crate::selection_drag::screen_point;
use crate::simulation::SimWorld;
use crate::unit_view::{UnitView, fixed_to_f32, world_position};

/// Цвет линии цели, если атаковать приказали: красный.
const ORDERED_COLOR: Color = Color::srgb(1.0, 0.15, 0.1);

/// Цвет линии цели, если враг встретился в пути: фиолетовый.
const ON_THE_MOVE_COLOR: Color = Color::srgb(0.8, 0.3, 1.0);

/// Цвет линии цели, если юнит атакует сам, со своего поста: голубой.
const ON_GUARD_COLOR: Color = Color::srgb(0.3, 0.9, 1.0);

/// Цвет круга дальности: красный.
const RANGE_COLOR: Color = Color::srgb(1.0, 0.3, 0.25);

/// Цвет круга погони и колечка на посту: синий.
const CHASE_COLOR: Color = Color::srgb(0.25, 0.45, 1.0);

/// Радиус колечка на посту, метры.
const POST_RADIUS: f32 = 0.5;

/// На каком расстоянии от середины цели остриё стрелки, метры. Чуть больше
/// половины диагонали куба (1,41 м): иначе стрелку закрыл бы сам юнит.
const ARROW_GAP: f32 = 1.6;

/// Длина стрелки и половина её ширины, метры.
const ARROW_LENGTH: f32 = 1.2;
const ARROW_HALF_WIDTH: f32 = 0.6;

/// Насколько выше середины юнита стоит подпись, метры.
const LABEL_HEIGHT: f32 = 1.8;

/// Размер букв подписи в логических пикселях.
const LABEL_FONT_SIZE: f32 = 12.0;

/// Линия от юнита к его цели, готовая к отрисовке.
pub struct TargetLine {
    /// Ломаная по земле от юнита до цели.
    pub line: Vec<Vec3>,
    /// Стрелка: крыло, остриё, другое крыло.
    pub arrow: [Vec3; 3],
    pub color: Color,
}

/// Круг на земле.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Circle {
    pub centre: Vec2Fixed,
    pub radius: f32,
    pub color: Color,
}

/// Линия цели юнита, и того, кто стреляет по дороге, тоже. `None`: он
/// никого не атакует или цель погибла, а новую он ещё не выбрал.
pub fn target_line(world: &SimulationWorld, unit: &Unit) -> Option<TargetLine> {
    let (target, color) = match unit.state {
        UnitState::Attacking { target, reason } => {
            let color = match reason {
                AttackReason::Ordered => ORDERED_COLOR,
                AttackReason::OnTheMove { .. } => ON_THE_MOVE_COLOR,
                AttackReason::OnGuard { .. } => ON_GUARD_COLOR,
            };
            (target, color)
        }
        UnitState::Moving => (unit.passing_target?, ON_THE_MOVE_COLOR),
        UnitState::Standing { .. }
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. }
        | UnitState::AttackMoving => {
            return None;
        }
    };
    let target = world.units.get(target)?;
    Some(TargetLine {
        line: path_line(&world.map, unit.position, &[target.position]),
        arrow: arrow(&world.map, unit.position, target.position),
        color,
    })
}

/// Стрелка на земле, которая смотрит из `from` в `to` и немного не доходит
/// до `to`.
fn arrow(map: &Map, from: Vec2Fixed, to: Vec2Fixed) -> [Vec3; 3] {
    let from = world_position(from);
    let to = world_position(to);
    // Плоские координаты Bevy: x и z.
    let from = Vec2::new(from.x, from.z);
    let to = Vec2::new(to.x, to.z);
    // Если точки совпали, направления нет: `normalize_or_zero` даёт ноль,
    // и стрелка сжимается в точку.
    let direction = (to - from).normalize_or_zero();
    arrow_head(map, to - direction * ARROW_GAP, direction)
}

/// Остриё стрелки на земле: две черты, которые сходятся в `tip`.
/// Точка и направление (длины 1) в плоских координатах Bevy: x и z.
pub fn arrow_head(map: &Map, tip: Vec2, direction: Vec2) -> [Vec3; 3] {
    // `perp` поворачивает вектор на четверть оборота.
    let side = direction.perp() * ARROW_HALF_WIDTH;
    let back = tip - direction * ARROW_LENGTH;
    [back + side, tip, back - side].map(|point| lifted_point(map, point.x, point.y))
}

/// Пост юнита. `None`: юнит едет или воюет по приказу, поста у него нет.
fn post_of(unit: &Unit) -> Option<Vec2Fixed> {
    match unit.state {
        UnitState::Standing { post }
        | UnitState::Returning { post }
        | UnitState::TakingCover { post } => Some(post),
        UnitState::Attacking { reason, .. } => match reason {
            AttackReason::OnGuard { post } => Some(post),
            AttackReason::Ordered | AttackReason::OnTheMove { .. } => None,
        },
        UnitState::Moving | UnitState::AttackMoving => None,
    }
}

/// Круги юнита: дальность оружия и наименьшая, если она есть, а если он может сам погнаться за врагом,
/// то ещё предел погони и колечко на посту. У безоружного кругов нет.
pub fn circles(world: &SimulationWorld, unit: &Unit) -> Vec<Circle> {
    let weapon = match world.game_data.weapon_of(unit.kind) {
        Some(weapon) => weapon,
        None => return Vec::new(),
    };
    let mut circles = vec![Circle {
        centre: unit.position,
        radius: fixed_to_f32(weapon.range),
        color: RANGE_COLOR,
    }];
    // Ближе этого круга гаубица не бьёт.
    if weapon.min_range() > SimFixed::ZERO {
        circles.push(Circle {
            centre: unit.position,
            radius: fixed_to_f32(weapon.min_range()),
            color: RANGE_COLOR,
        });
    }
    // С безвредным оружием юнит за врагом не едет (`sim::pursuit`).
    if weapon.damage > 0
        && let Some(post) = post_of(unit)
        && let Some(limit) = chase_limit(&world.game_data, unit.stance)
    {
        for radius in [fixed_to_f32(limit), POST_RADIUS] {
            circles.push(Circle {
                centre: post,
                radius,
                color: CHASE_COLOR,
            });
        }
    }
    circles
}

/// Подпись над юнитом: две строки.
pub fn label_text(world: &SimulationWorld, unit: &Unit) -> String {
    let max_health = world.game_data.unit_stats(unit.kind).max_health;
    let mut text = format!(
        "#{} {}\nHP {}/{}",
        unit.id.index,
        state_text(unit),
        unit.health,
        max_health
    );
    if unit.reload_left > 0 {
        // Округление вверх до десятой: пока оружие не заряжено, нуля
        // в подписи быть не должно.
        let tenths = (unit.reload_left * 10).div_ceil(TICKS_PER_SECOND);
        text.push_str(&format!(", reload {}.{}s", tenths / 10, tenths % 10));
    }
    // Обычный режим не пишется: так заметнее остальные.
    match unit.stance {
        Stance::Defensive => {}
        Stance::HoldPosition | Stance::HoldFire | Stance::Aggressive => {
            text.push_str(", ");
            text.push_str(stance_words(unit.stance));
        }
    }
    text
}

/// Показывать ли круги и подпись этого юнита: он выделен или не выделен
/// никто.
pub fn is_shown(selected: &[UnitId], id: UnitId) -> bool {
    selected.is_empty() || selected.contains(&id)
}

/// Рисует линии целей, если слой включён. Работает каждый кадр.
pub fn draw_targets(debug_draw: Res<DebugDraw>, sim_world: Res<SimWorld>, mut gizmos: Gizmos) {
    if !debug_draw.targets {
        return;
    }
    for unit in sim_world.world.units.iter() {
        if let Some(target) = target_line(&sim_world.world, unit) {
            gizmos.linestrip(target.line, target.color);
            gizmos.linestrip(target.arrow, target.color);
        }
    }
}

/// Рисует круги, если слой включён. Работает каждый кадр.
pub fn draw_circles(
    debug_draw: Res<DebugDraw>,
    selection: Res<Selection>,
    sim_world: Res<SimWorld>,
    mut gizmos: Gizmos,
) {
    if !debug_draw.circles {
        return;
    }
    for unit in sim_world.world.units.iter() {
        if !is_shown(&selection.units, unit.id) {
            continue;
        }
        for circle in circles(&sim_world.world, unit) {
            let centre = world_position(circle.centre);
            let ring = ring_on_ground(&sim_world.world.map, centre, circle.radius);
            gizmos.linestrip(ring, circle.color);
        }
    }
}

/// Пишет состояние над юнитами, если слой включён. Работает в расписании
/// `EguiPrimaryContextPass`, как окна инспектора и консоли.
///
/// Место подписи берётся у нарисованной формы, а не из симуляции: форма
/// между тиками едет плавно, и подпись не должна от неё отставать.
pub fn draw_labels(
    mut contexts: EguiContexts,
    debug_draw: Res<DebugDraw>,
    selection: Res<Selection>,
    sim_world: Res<SimWorld>,
    cameras: Query<(&Camera, &Transform), With<CameraRig>>,
    views: Query<(&UnitView, &Transform)>,
) -> Result {
    if !debug_draw.labels {
        return Ok(());
    }
    let (camera, camera_transform) = cameras.single()?;
    // Фоновый слой egui: подписи лежат под окнами и мышь не занимают.
    let painter = contexts
        .ctx_mut()?
        .layer_painter(egui::LayerId::background());

    for (view, transform) in &views {
        if !is_shown(&selection.units, view.id) {
            continue;
        }
        let unit = match sim_world.world.units.get(view.id) {
            Some(unit) => unit,
            // Формы погибших убирает `unit_shapes::remove_dead` сразу
            // после шага мира.
            None => panic!("draw_labels: {:?} is not in the world", view.id),
        };
        let above = transform.translation + Vec3::Y * LABEL_HEIGHT;
        let point = match screen_point(camera, camera_transform, above) {
            Some(point) => egui::pos2(point.x, point.y),
            // Юнит за спиной камеры.
            None => continue,
        };
        // Вне окна: раскладывать буквы незачем.
        if !painter.clip_rect().contains(point) {
            continue;
        }
        let text = painter.layout_no_wrap(
            label_text(&sim_world.world, unit),
            egui::FontId::monospace(LABEL_FONT_SIZE),
            egui::Color32::WHITE,
        );
        // Середина нижнего края подписи стоит в найденной точке.
        let place = egui::Align2::CENTER_BOTTOM.anchor_size(point, text.size());
        // Тёмная подложка: белые буквы на светлой форме не читаются.
        painter.rect_filled(place, 0.0, egui::Color32::from_black_alpha(150));
        painter.galley(place.min, text, egui::Color32::WHITE);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{ENEMY_SIDE, PLAYER_SIDE};
    use sim::unit::UnitKind;

    /// Мир 64 на 64 клетки: пехотинец игрока в (20, 20) и машина врага
    /// в (40, 20).
    fn two_enemies() -> (SimulationWorld, UnitId, UnitId) {
        let mut world = SimulationWorld::new(1, Map::new(64, 64));
        let own = world.create_unit(point(20, 20), UnitKind::Infantry, PLAYER_SIDE);
        let enemy = world.create_unit(point(40, 20), UnitKind::Vehicle, ENEMY_SIDE);
        (world, own, enemy)
    }

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn unit(world: &SimulationWorld, id: UnitId) -> &Unit {
        world.units.get(id).expect("the unit is in the world")
    }

    #[test]
    fn howitzer_has_a_second_circle_for_its_minimum_range() {
        let (mut world, _, _) = two_enemies();
        let id = world.create_unit(point(60, 60), UnitKind::Artillery, PLAYER_SIDE);
        world.units.get_mut(id).expect("alive").stance = Stance::HoldPosition;
        assert_eq!(
            circles(&world, unit(&world, id)),
            vec![
                circle(point(60, 60), 80.0, RANGE_COLOR),
                circle(point(60, 60), 25.0, RANGE_COLOR),
            ]
        );
    }

    /// Задаёт состояние напрямую: здесь проверяется картинка, а не то,
    /// как юнит в него попадает.
    fn set_state(world: &mut SimulationWorld, id: UnitId, state: UnitState) {
        world
            .units
            .get_mut(id)
            .expect("the unit is in the world")
            .state = state;
    }

    fn circle(centre: Vec2Fixed, radius: f32, color: Color) -> Circle {
        Circle {
            centre,
            radius,
            color,
        }
    }

    #[test]
    fn target_line_goes_to_the_target_and_its_color_tells_the_reason() {
        let (mut world, own, enemy) = two_enemies();
        let goal = point(60, 20);
        let post = point(20, 20);
        for (reason, color) in [
            (AttackReason::Ordered, ORDERED_COLOR),
            (AttackReason::OnTheMove { goal }, ON_THE_MOVE_COLOR),
            (AttackReason::OnGuard { post }, ON_GUARD_COLOR),
        ] {
            let target = enemy;
            set_state(&mut world, own, UnitState::Attacking { target, reason });
            let line = target_line(&world, unit(&world, own)).expect("there is a target");
            assert_eq!(line.color, color);
            let first = line.line.first().expect("the line is not empty");
            let last = line.line.last().expect("the line is not empty");
            assert!((first.x - 20.0).abs() < 0.001 && (first.z + 20.0).abs() < 0.001);
            assert!((last.x - 40.0).abs() < 0.001 && (last.z + 20.0).abs() < 0.001);
        }
    }

    #[test]
    fn arrow_points_at_the_target_and_stops_before_it() {
        let map = Map::new(64, 64);
        let [left, tip, right] = arrow(&map, point(20, 20), point(40, 20));
        assert!((tip.x - (40.0 - ARROW_GAP)).abs() < 0.001);
        assert!((tip.z + 20.0).abs() < 0.001);
        // Крылья позади острия, по разные стороны линии.
        for wing in [left, right] {
            assert!((wing.x - (tip.x - ARROW_LENGTH)).abs() < 0.001);
        }
        assert!(((left.z - right.z).abs() - 2.0 * ARROW_HALF_WIDTH).abs() < 0.001);

        // Встречная стрелка стоит у другого конца той же линии.
        let [_, other_tip, _] = arrow(&map, point(40, 20), point(20, 20));
        assert!((other_tip.x - (20.0 + ARROW_GAP)).abs() < 0.001);
        // Две точки в одном месте: стрелка вырождается, но числа конечны.
        for corner in arrow(&map, point(20, 20), point(20, 20)) {
            assert!(corner.is_finite());
        }
    }

    #[test]
    fn no_target_line_without_an_attack_or_with_a_dead_target() {
        let (mut world, own, enemy) = two_enemies();
        let post = point(20, 20);
        for state in [
            UnitState::Standing { post },
            UnitState::Moving,
            UnitState::Returning { post },
            UnitState::AttackMoving,
        ] {
            set_state(&mut world, own, state);
            assert!(
                target_line(&world, unit(&world, own)).is_none(),
                "{state:?}"
            );
        }

        let attacking = UnitState::Attacking {
            target: enemy,
            reason: AttackReason::Ordered,
        };
        set_state(&mut world, own, attacking);
        assert!(target_line(&world, unit(&world, own)).is_some());
        world.units.mark_for_removal(enemy);
        world.units.remove_marked();
        assert!(target_line(&world, unit(&world, own)).is_none());
    }

    #[test]
    fn unit_firing_on_the_move_has_a_target_line() {
        let (mut world, own, enemy) = two_enemies();
        set_state(&mut world, own, UnitState::Moving);
        world.units.get_mut(own).expect("alive").passing_target = Some(enemy);
        let line = target_line(&world, unit(&world, own)).expect("there is a target");
        assert_eq!(line.color, ON_THE_MOVE_COLOR);
    }

    #[test]
    fn range_is_around_the_unit_and_the_chase_limit_around_its_post() {
        let (mut world, own, enemy) = two_enemies();
        // Юнит уже отъехал от поста.
        let post = point(14, 20);
        let on_guard = UnitState::Attacking {
            target: enemy,
            reason: AttackReason::OnGuard { post },
        };
        for state in [
            UnitState::Standing { post },
            UnitState::Returning { post },
            on_guard,
        ] {
            for (stance, limit) in [(Stance::Defensive, 10.0), (Stance::Aggressive, 30.0)] {
                set_state(&mut world, own, state);
                world.units.get_mut(own).expect("alive").stance = stance;
                assert_eq!(
                    circles(&world, unit(&world, own)),
                    vec![
                        circle(point(20, 20), 30.0, RANGE_COLOR),
                        circle(post, limit, CHASE_COLOR),
                        circle(post, POST_RADIUS, CHASE_COLOR),
                    ],
                    "{state:?} {stance:?}"
                );
            }
        }
    }

    #[test]
    fn unit_that_will_not_chase_has_only_the_range() {
        let (mut world, own, enemy) = two_enemies();
        let only_range = vec![circle(point(20, 20), 30.0, RANGE_COLOR)];

        // Приказ: поста нет.
        for state in [
            UnitState::Moving,
            UnitState::AttackMoving,
            UnitState::Attacking {
                target: enemy,
                reason: AttackReason::Ordered,
            },
            UnitState::Attacking {
                target: enemy,
                reason: AttackReason::OnTheMove {
                    goal: point(60, 20),
                },
            },
        ] {
            set_state(&mut world, own, state);
            assert_eq!(circles(&world, unit(&world, own)), only_range, "{state:?}");
        }

        // Режим без погони.
        let post = point(20, 20);
        set_state(&mut world, own, UnitState::Standing { post });
        for stance in [Stance::HoldPosition, Stance::HoldFire] {
            world.units.get_mut(own).expect("alive").stance = stance;
            assert_eq!(circles(&world, unit(&world, own)), only_range);
        }

        // Погоня отключена числом в файле.
        world.units.get_mut(own).expect("alive").stance = Stance::Defensive;
        assert_eq!(circles(&world, unit(&world, own)).len(), 3);
        world.game_data.defensive_chase = SimFixed::ZERO;
        assert_eq!(circles(&world, unit(&world, own)), only_range);

        // Безвредное оружие, потом никакого.
        world.game_data.defensive_chase = SimFixed::from_int(10);
        world.game_data.weapons[0].damage = 0;
        assert_eq!(circles(&world, unit(&world, own)), only_range);
        world.game_data.infantry.weapon = None;
        assert_eq!(circles(&world, unit(&world, own)), Vec::new());
    }

    #[test]
    fn label_names_the_state_the_health_the_reload_and_the_stance() {
        let (mut world, own, enemy) = two_enemies();
        assert_eq!(
            label_text(&world, unit(&world, own)),
            "#0 standing\nHP 40/40"
        );

        let attacking = UnitState::Attacking {
            target: enemy,
            reason: AttackReason::Ordered,
        };
        set_state(&mut world, own, attacking);
        let infantry = world.units.get_mut(own).expect("alive");
        infantry.health = 35;
        infantry.reload_left = 18;
        infantry.stance = Stance::HoldFire;
        assert_eq!(
            label_text(&world, unit(&world, own)),
            "#0 attacking unit 1\nHP 35/40, reload 0.6s, hold fire"
        );

        // Один тик до выстрела это ещё не ноль; больше секунды тоже
        // печатается верно.
        for (ticks, words) in [
            (1, "reload 0.1s"),
            (30, "reload 1.0s"),
            (100, "reload 3.4s"),
        ] {
            world.units.get_mut(own).expect("alive").reload_left = ticks;
            let text = label_text(&world, unit(&world, own));
            assert!(text.contains(words), "{ticks}: {text}");
        }
    }

    #[test]
    fn selected_units_are_shown_and_without_a_selection_everybody() {
        let (_, own, enemy) = two_enemies();
        assert!(is_shown(&[], own));
        assert!(is_shown(&[], enemy));
        assert!(is_shown(&[own], own));
        assert!(!is_shown(&[own], enemy));
    }
}
