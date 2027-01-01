//! Значки выбитых модулей над машинами.
//!
//! Танк без гусеницы стоит, танк без орудия молчит, и со стороны это
//! похоже на ошибку игры. Значок объясняет причину: слово называет модуль,
//! полоска под ним показывает, сколько ремонта уже сделано.
//!
//! В отличие от отладочных подписей (`combat_debug`) значки видны всегда,
//! без клавиш и выделения, у своих и у врагов. Выбито несколько модулей:
//! значки стоят столбиком.
//!
//! Рисует egui: слово одного размера на любом отдалении камеры. Слова
//! вместо картинок временно, вид интерфейса игрока это веха 13.
//!
//! Что показать, решает обычная функция `badges`, её проверяют тесты.
//! Система только выводит готовое.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use sim::modules::Module;
use sim::unit::Unit;
use sim::world::World as SimulationWorld;

use crate::camera::CameraRig;
use crate::selection_drag::screen_point;
use crate::simulation::SimWorld;
use crate::unit_view::UnitView;

/// Насколько выше середины юнита низ значка, метры.
const BADGE_HEIGHT: f32 = 2.2;

/// Размер значка в логических пикселях. Ширина одна у всех, чтобы столбик
/// был ровным; самое длинное слово в неё помещается.
const BADGE_SIZE: egui::Vec2 = egui::vec2(56.0, 20.0);

/// Просвет между значками столбика, пиксели.
const BADGE_GAP: f32 = 2.0;

/// Размер букв, пиксели.
const FONT_SIZE: f32 = 12.0;

/// Высота полоски ремонта, пиксели.
const BAR_HEIGHT: f32 = 4.0;

/// Цвет слова и полоски: пурпурный, светлее вспышки «модуль выбит».
const BADGE_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 140, 240);

/// Один значок.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Badge {
    word: &'static str,
    /// Сколько ремонта сделано: 0 только что выбит, 1 починен.
    repaired: f32,
}

/// Слово на значке. Заглавными, в отличие от `world_dump::module_text`:
/// мелкие буквы на ходу не читаются.
fn badge_word(module: Module) -> &'static str {
    match module {
        Module::Tracks => "TRACKS",
        Module::Engine => "ENGINE",
        Module::Gun => "GUN",
    }
}

/// Значки юнита. Пусто: все модули целы.
fn badges(world: &SimulationWorld, unit: &Unit) -> Vec<Badge> {
    // Ноль бывает только у вида без модулей, а у него и выбитых нет:
    // до деления дело не дойдёт.
    let full_repair = world.game_data.repair_ticks_of(unit.kind);
    let mut badges = Vec::new();
    for (module, ticks_left) in unit.modules.broken() {
        badges.push(Badge {
            word: badge_word(module),
            repaired: 1.0 - ticks_left as f32 / full_repair as f32,
        });
    }
    badges
}

/// Рисует значки. Работает в расписании `EguiPrimaryContextPass`.
///
/// Место берётся у нарисованной формы, а не из симуляции: форма между
/// тиками едет плавно, и значок не должен от неё отставать.
pub fn draw(
    mut contexts: EguiContexts,
    sim_world: Res<SimWorld>,
    cameras: Query<(&Camera, &Transform), With<CameraRig>>,
    views: Query<(&UnitView, &Transform)>,
) -> Result {
    let (camera, camera_transform) = cameras.single()?;
    // Фоновый слой egui: значки лежат под окнами и мышь не занимают.
    let painter = contexts
        .ctx_mut()?
        .layer_painter(egui::LayerId::background());

    for (view, transform) in &views {
        let unit = match sim_world.world.units.get(view.id) {
            Some(unit) => unit,
            // Формы погибших убирает `unit_shapes::remove_dead` сразу
            // после шага мира.
            None => panic!("module_badges: {:?} is not in the world", view.id),
        };
        let badges = badges(&sim_world.world, unit);
        if badges.is_empty() {
            continue;
        }
        let above = transform.translation + Vec3::Y * BADGE_HEIGHT;
        let mut bottom = match screen_point(camera, camera_transform, above) {
            Some(point) => egui::pos2(point.x, point.y),
            // Юнит за спиной камеры.
            None => continue,
        };
        for badge in badges {
            draw_badge(&painter, bottom, badge);
            // Ось y экрана смотрит вниз: следующий значок выше.
            bottom.y -= BADGE_SIZE.y + BADGE_GAP;
        }
    }
    Ok(())
}

/// Рисует один значок. `bottom` это середина его нижнего края.
fn draw_badge(painter: &egui::Painter, bottom: egui::Pos2, badge: Badge) {
    let place = egui::Align2::CENTER_BOTTOM.anchor_size(bottom, BADGE_SIZE);
    // Тёмная подложка: без неё слово теряется на светлой земле.
    painter.rect_filled(place, 0.0, egui::Color32::from_black_alpha(180));
    painter.text(
        place.center_top(),
        egui::Align2::CENTER_TOP,
        badge.word,
        egui::FontId::monospace(FONT_SIZE),
        BADGE_COLOR,
    );
    let bar = egui::Rect::from_min_size(
        egui::pos2(place.left(), place.bottom() - BAR_HEIGHT),
        egui::vec2(BADGE_SIZE.x * badge.repaired, BAR_HEIGHT),
    );
    painter.rect_filled(bar, 0.0, BADGE_COLOR);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::game_data::GameData;
    use sim::map::Map;
    use sim::unit::{Side, UnitId, UnitKind};
    use sim::vec2::Vec2Fixed;

    /// Мир с модулями и одним целым танком. Третье число: полный ремонт.
    fn world_with_tank() -> (SimulationWorld, UnitId, u32) {
        let mut world =
            SimulationWorld::with_data(1, Map::new(8, 8), GameData::reference_with_armor());
        let at = Vec2Fixed::from_ints(5, 5);
        let id = world.create_unit(at, UnitKind::Vehicle, Side::First);
        let full_repair = world.game_data.repair_ticks_of(UnitKind::Vehicle);
        (world, id, full_repair)
    }

    /// Значки танка, у которого до конца ремонта `module` осталось `ticks`.
    fn badges_with(module: Module, ticks: u32) -> Vec<Badge> {
        let (mut world, id, _) = world_with_tank();
        let unit = world.units.get_mut(id).expect("юнит создан");
        unit.modules.break_module(module, ticks);
        badges(&world, world.units.get(id).expect("юнит создан"))
    }

    #[test]
    fn intact_unit_has_no_badges() {
        let (world, id, _) = world_with_tank();
        let unit = world.units.get(id).expect("юнит создан");
        assert!(badges(&world, unit).is_empty());
    }

    #[test]
    fn badge_names_the_module_and_its_bar_grows_with_the_repair() {
        let (_, _, full) = world_with_tank();
        for (module, word) in [
            (Module::Tracks, "TRACKS"),
            (Module::Engine, "ENGINE"),
            (Module::Gun, "GUN"),
        ] {
            for (ticks, repaired) in [(full, 0.0), (full / 2, 0.5)] {
                assert_eq!(badges_with(module, ticks), vec![Badge { word, repaired }]);
            }
        }
    }

    #[test]
    fn two_broken_modules_give_two_badges() {
        let (mut world, id, full) = world_with_tank();
        let unit = world.units.get_mut(id).expect("юнит создан");
        unit.modules.break_module(Module::Gun, full);
        unit.modules.break_module(Module::Tracks, full / 2);
        let badges = badges(&world, world.units.get(id).expect("юнит создан"));
        let words: Vec<&str> = badges.iter().map(|badge| badge.word).collect();
        assert_eq!(words, vec!["TRACKS", "GUN"]);
    }
}
