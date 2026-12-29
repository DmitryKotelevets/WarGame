//! Клавиши режимов для выделенных юнитов:
//! - `H`: держать позицию (`Stance::HoldPosition`);
//! - `T`: не открывать огонь (`Stance::HoldFire`);
//! - `V`: агрессивный (`Stance::Aggressive`).
//!
//! Повторное нажатие возвращает обычный режим, если в этом режиме уже все
//! выделенные свои; иначе режим получают все. Так из смешанного отряда
//! одно нажатие всегда делает одинаковый.
//!
//! Мир меняется командой `Command::SetStance`, как и приказами мышью
//! (`orders.rs`). Клиент смотрит на режим юнита в мире, а на паузе команда
//! ждёт в очереди: до снятия паузы второе нажатие повторит то же самое.
//!
//! Кнопки на экране появятся в вехе 13. Какой режим у юнита сейчас,
//! показывает инспектор.

use bevy::prelude::*;
use sim::command::Command;
use sim::stance::Stance;
use sim::unit::UnitId;
use sim::unit_store::UnitStore;

use crate::orders::own_units;
use crate::scenario_run::ScenarioRun;
use crate::selection::Selection;
use crate::simulation::SimWorld;

/// Система: ставит команду режима по клавише. Работает каждый кадр после
/// выделения мышью.
pub fn give_stance(
    keys: Res<ButtonInput<KeyCode>>,
    selection: Res<Selection>,
    mut sim_world: ResMut<SimWorld>,
    run: Option<ResMut<ScenarioRun>>,
) {
    let wanted = if keys.just_pressed(KeyCode::KeyH) {
        Stance::HoldPosition
    } else if keys.just_pressed(KeyCode::KeyT) {
        Stance::HoldFire
    } else if keys.just_pressed(KeyCode::KeyV) {
        Stance::Aggressive
    } else {
        return;
    };
    let units = own_units(&selection.units, &sim_world.world.units);
    if units.is_empty() {
        return;
    }

    let stance = toggled(&units, &sim_world.world.units, wanted);
    let tick = sim_world.world.tick;
    sim_world
        .world
        .schedule_command(tick, Command::SetStance { units, stance });

    // Прогон сценария с этого момента расходится с прогоном без окна.
    if let Some(mut run) = run {
        run.modified = true;
    }
}

/// Какой режим дать: `wanted`, а если он уже у всех, то обычный.
fn toggled(selected: &[UnitId], units: &UnitStore, wanted: Stance) -> Stance {
    for id in selected {
        match units.get(*id) {
            Some(unit) if unit.stance == wanted => {}
            Some(_) => return wanted,
            None => panic!("toggled: own unit {id:?} is not in the world"),
        }
    }
    Stance::Defensive
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{ENEMY_SIDE, PLAYER_SIDE};
    use sim::map::Map;
    use sim::unit::UnitKind;
    use sim::vec2::Vec2Fixed;

    /// Приложение без окна: два своих юнита, один чужой, выделены все.
    fn test_app() -> (App, Vec<UnitId>) {
        let mut world = sim::world::World::new(1, Map::new(32, 32));
        let mut ids = Vec::new();
        for (x, side) in [(10, PLAYER_SIDE), (20, PLAYER_SIDE), (30, ENEMY_SIDE)] {
            let at = Vec2Fixed::from_ints(x, 10);
            ids.push(world.create_unit(at, UnitKind::Infantry, side));
        }
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(Selection { units: ids.clone() })
            .insert_resource(SimWorld { world })
            .add_systems(Update, give_stance);
        (app, ids)
    }

    /// Кадр с нажатой клавишей и шаг мира после него.
    fn press(app: &mut App, key: KeyCode) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(key);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
        app.world_mut().resource_mut::<SimWorld>().world.step();
    }

    fn stances(app: &App) -> Vec<Stance> {
        let units = &app.world().resource::<SimWorld>().world.units;
        units.iter().map(|unit| unit.stance).collect()
    }

    #[test]
    fn key_sets_the_stance_of_own_units_and_the_second_press_takes_it_back() {
        for (key, stance) in [
            (KeyCode::KeyH, Stance::HoldPosition),
            (KeyCode::KeyT, Stance::HoldFire),
            (KeyCode::KeyV, Stance::Aggressive),
        ] {
            let (mut app, _) = test_app();
            press(&mut app, key);
            // Чужой не слушается.
            assert_eq!(stances(&app), vec![stance, stance, Stance::Defensive]);
            press(&mut app, key);
            assert_eq!(stances(&app), vec![Stance::Defensive; 3]);
        }
    }

    #[test]
    fn mixed_squad_gets_one_stance() {
        let (mut app, ids) = test_app();
        app.world_mut().resource_mut::<Selection>().units = vec![ids[0]];
        press(&mut app, KeyCode::KeyH);
        app.world_mut().resource_mut::<Selection>().units = ids;
        press(&mut app, KeyCode::KeyH);
        let hold = Stance::HoldPosition;
        assert_eq!(stances(&app), vec![hold, hold, Stance::Defensive]);
    }

    #[test]
    fn nothing_is_queued_without_own_units_or_without_the_key() {
        let (mut app, ids) = test_app();
        app.update();
        app.world_mut().resource_mut::<Selection>().units = vec![ids[2]];
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::KeyH);
        app.update();
        assert!(app.world().resource::<SimWorld>().world.commands.is_empty());
    }
}
