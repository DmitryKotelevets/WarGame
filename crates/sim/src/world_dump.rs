//! Мир и юнит текстом, для отладки.
//!
//! Хеш говорит, что два мира разные, но не говорит чем. Этот модуль
//! печатает мир так, чтобы его можно было прочитать глазами: тик, юниты,
//! снаряды, остовы, события последнего тика, команды в очереди, запросы пути. Текст читает агент через MCP-сервер
//! (`tools`) и человек в терминале.
//!
//! Функции лежат в `sim`, а не в `tools`, по правилу из `design.md`:
//! инструменты отладки не имеют своей логики чтения мира и зовут те же
//! функции, что и тесты. Здесь же они и проверяются.
//!
//! Обе функции только читают мир и на симуляцию не влияют. Формат текста
//! не часть правил игры: его можно менять, не трогая `SIM_VERSION`.
//!
//! Координаты печатаются с четырьмя знаками после запятой, остаток
//! отбрасывается (см. `Debug` у `Fixed`). Два разных числа могут
//! напечататься одинаково, поэтому `unit_dump` рядом пишет точное
//! значение `raw`.

use crate::armor::ArmorSide;
use crate::command::Command;
use crate::cover::{Cover, unit_cover};
use crate::event::WorldEvent;
use crate::modules::{Module, Modules};
use crate::path_queue::Waiting;
use crate::squad::{reload_ticks_of_unit, soldiers_alive};
use crate::stance::Stance;
use crate::unit::{Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Весь мир текстом: по строке на юнит, команду и запрос пути.
/// Каждая строка кончается `\n`.
pub fn world_dump(world: &World) -> String {
    let mut text = String::new();

    text.push_str(&format!(
        "sim v{}, tick {}\n",
        crate::SIM_VERSION,
        world.tick.raw()
    ));
    text.push_str(&format!("hash {}\n", world.hash()));
    // `{:016x}`: шестнадцатеричная запись ровно в 16 цифр, с нулями
    // впереди. Так же печатается хеш.
    text.push_str(&format!("rng 0x{:016x}\n", world.rng.state()));
    text.push_str(&format!(
        "map {} x {} cells\n",
        world.map.size_x(),
        world.map.size_y()
    ));

    text.push_str(&format!("units {}\n", world.units.len()));
    for unit in world.units.iter() {
        text.push_str(&format!(
            "  {}: {} at {}, {}, {}, side {}, health {}, stance {}{}\n",
            unit_name(unit.id),
            kind_text(unit.kind),
            point_text(unit.position),
            place_text(world, unit.position),
            activity_text(world, unit),
            side_text(unit.side),
            unit.health,
            stance_text(unit.stance),
            // Целые модули не печатаются: это обычный случай.
            match modules_text(&unit.modules) {
                Some(modules) => format!(", broken {modules}"),
                None => String::new(),
            }
        ));
    }

    text.push_str(&format!("shells {}\n", world.shells.len()));
    for shell in &world.shells {
        text.push_str(&format!(
            "  at {}, step {}, side {}, {} ticks left, damage {}, penetration {}{}\n",
            point_text(shell.position),
            point_text(shell.step),
            side_text(shell.side),
            shell.ticks_left,
            shell.damage,
            shell.penetration,
            // У прямого снаряда не печатается: это обычный случай.
            match &shell.lob {
                Some(lob) => format!(
                    ", lobbed for {} ticks, blast {:?}",
                    lob.flight_ticks, lob.blast_radius
                ),
                None => String::new(),
            }
        ));
    }

    text.push_str(&format!("wrecks {}\n", world.wrecks.len()));
    for wreck in &world.wrecks {
        text.push_str(&format!(
            "  cell {}, {}, heading {}, disappears at tick {}\n",
            wreck.cell.x,
            wreck.cell.y,
            point_text(wreck.heading),
            wreck.disappears_at.raw()
        ));
    }

    // События последнего тика: в хеш они не входят, но по ним видно,
    // кто сейчас стрелял и попал.
    text.push_str(&format!("events {}\n", world.events.len()));
    for event in &world.events {
        text.push_str(&format!("  {}\n", event_text(event)));
    }

    let commands = world.commands.scheduled();
    text.push_str(&format!("commands {}\n", commands.len()));
    for scheduled in commands {
        // Все варианты перечислены: новая команда без строки в дампе
        // не скомпилируется.
        match &scheduled.command {
            Command::MoveTo { unit, target } => text.push_str(&format!(
                "  tick {}: move {} to {}\n",
                scheduled.tick.raw(),
                unit_name(*unit),
                point_text(*target)
            )),
            Command::MoveGroup { units, target } => {
                // Юниты через запятую в порядке списка приказа.
                let mut names = Vec::new();
                for unit in units {
                    names.push(unit_name(*unit));
                }
                text.push_str(&format!(
                    "  tick {}: move group of {} ({}) to {}\n",
                    scheduled.tick.raw(),
                    units.len(),
                    names.join(", "),
                    point_text(*target)
                ));
            }
            Command::Attack { units, target } => text.push_str(&format!(
                "  tick {}: group of {} attacks {}\n",
                scheduled.tick.raw(),
                units.len(),
                unit_name(*target)
            )),
            Command::AttackMove { units, target } => text.push_str(&format!(
                "  tick {}: attack-move group of {} to {}\n",
                scheduled.tick.raw(),
                units.len(),
                point_text(*target)
            )),
            Command::SpawnUnit {
                kind,
                side,
                position,
            } => text.push_str(&format!(
                "  tick {}: spawn {} at {}, side {}\n",
                scheduled.tick.raw(),
                kind_text(*kind),
                point_text(*position),
                side_text(*side)
            )),
            Command::SetGameData(_) => {
                text.push_str(&format!("  tick {}: set game data\n", scheduled.tick.raw()));
            }
            Command::SetStance { units, stance } => text.push_str(&format!(
                "  tick {}: stance {} for a group of {}\n",
                scheduled.tick.raw(),
                stance_text(*stance),
                units.len()
            )),
            Command::Face { units, direction } => text.push_str(&format!(
                "  tick {}: face {} for a group of {}\n",
                scheduled.tick.raw(),
                point_text(*direction),
                units.len()
            )),
        }
    }

    let requests = world.path_queue.requests();
    text.push_str(&format!("path requests {}\n", requests.len()));
    for (index, request) in requests.iter().enumerate() {
        let (who, target) = match request {
            Waiting::Unit(request) => (unit_name(request.unit), request.target),
            // Только те, кто ещё без пути: при раздаче группа тает.
            Waiting::Group(group) => (format!("group of {}", group.members.len()), group.target),
        };
        text.push_str(&format!(
            "  {who} to {}{}\n",
            point_text(target),
            search_text(world, index)
        ));
    }

    text
}

/// Один юнит подробно: вид, точная позиция, курс, ствол, скорость, клетка,
/// сторона, здоровье, бойцы отряда, укрытие, весь путь, его запрос
/// пути и его команды в очереди. Каждая строка кончается `\n`.
///
/// Юнит передаётся ссылкой, а не идентификатором: кто вызывает, тот
/// уже нашёл его в `world.units`.
pub fn unit_dump(world: &World, unit: &Unit) -> String {
    let mut text = String::new();

    text.push_str(&format!("{}\n", unit_name(unit.id)));
    text.push_str(&format!("kind {}\n", kind_text(unit.kind)));
    text.push_str(&format!(
        "position {}, raw ({}, {})\n",
        point_text(unit.position),
        unit.position.x.raw(),
        unit.position.y.raw()
    ));
    // Курс и скорость с точными `raw`: по ним видно, довернула ли
    // техника и разогналась ли, а округлённая запись этого не покажет.
    text.push_str(&format!(
        "heading {}, raw ({}, {})\n",
        point_text(unit.heading),
        unit.heading.x.raw(),
        unit.heading.y.raw()
    ));
    text.push_str(&format!(
        "aim {}, raw ({}, {})\n",
        point_text(unit.aim),
        unit.aim.x.raw(),
        unit.aim.y.raw()
    ));
    text.push_str(&format!(
        "speed {:?}, raw {}\n",
        unit.speed,
        unit.speed.raw()
    ));

    match world.map.cell_at(unit.position) {
        Some(cell) => {
            let passable = if world.map.is_passable(cell) {
                "passable"
            } else {
                "impassable"
            };
            text.push_str(&format!("cell ({}, {}), {passable}\n", cell.x, cell.y));
        }
        None => text.push_str("outside the map\n"),
    }

    text.push_str(&format!("side {}\n", side_text(unit.side)));
    let stats = world.game_data.unit_stats(unit.kind);
    text.push_str(&format!("health {} of {}\n", unit.health, stats.max_health));
    // Строка есть только у отряда: у машины бойцов нет.
    if let (Some(alive), Some(squad)) = (soldiers_alive(stats, unit.health), stats.squad) {
        text.push_str(&format!("soldiers {alive} of {squad}\n"));
    }
    if let Some(cover) = cover_text(world, unit) {
        text.push_str(&format!("cover from {cover}\n"));
    }
    text.push_str(&format!(
        "reload {} of {} ticks\n",
        unit.reload_left,
        reload_ticks_of_unit(&world.game_data, unit)
    ));
    text.push_str(&format!("stance {}\n", stance_text(unit.stance)));
    if let Some(threat) = unit.threat {
        text.push_str(&format!("threat {}\n", unit_name(threat)));
    }
    if let Some(facing) = unit.facing {
        text.push_str(&format!("ordered facing {}\n", point_text(facing)));
    }
    if let Some(modules) = modules_text(&unit.modules) {
        text.push_str(&format!("broken {modules}\n"));
    }

    text.push_str(&format!("path {}\n", count_text(unit.path.len(), "point")));
    for point in &unit.path {
        text.push_str(&format!("  {}\n", point_text(*point)));
    }

    text.push_str(&path_request_text(world, unit.id));

    // Сначала считаем свои команды: их число стоит в строке перед ними.
    let mut command_lines = Vec::new();
    for scheduled in world.commands.scheduled() {
        match &scheduled.command {
            Command::MoveTo {
                unit: ordered,
                target,
            } => {
                if *ordered == unit.id {
                    command_lines.push(format!(
                        "  tick {}: move to {}\n",
                        scheduled.tick.raw(),
                        point_text(*target)
                    ));
                }
            }
            Command::MoveGroup { units, target } => {
                // Своё место юнит узнает, только когда приказ
                // применится: здесь известна лишь общая точка группы.
                if units.contains(&unit.id) {
                    command_lines.push(format!(
                        "  tick {}: move with a group of {} to {}\n",
                        scheduled.tick.raw(),
                        units.len(),
                        point_text(*target)
                    ));
                }
            }
            Command::Attack { units, target } => {
                if units.contains(&unit.id) {
                    command_lines.push(format!(
                        "  tick {}: attack {} with a group of {}\n",
                        scheduled.tick.raw(),
                        unit_name(*target),
                        units.len()
                    ));
                }
            }
            Command::AttackMove { units, target } => {
                if units.contains(&unit.id) {
                    command_lines.push(format!(
                        "  tick {}: attack-move with a group of {} to {}\n",
                        scheduled.tick.raw(),
                        units.len(),
                        point_text(*target)
                    ));
                }
            }
            Command::SpawnUnit {
                kind: _,
                side: _,
                position: _,
            } => {
                // Команда создания ничья: юнита, которому она
                // принадлежала бы, ещё нет.
            }
            Command::SetGameData(_) => {
                // Параметры меняются у всех, а не у этого юнита.
            }
            Command::SetStance { units, stance } => {
                if units.contains(&unit.id) {
                    command_lines.push(format!(
                        "  tick {}: stance {}\n",
                        scheduled.tick.raw(),
                        stance_text(*stance)
                    ));
                }
            }
            Command::Face { units, direction } => {
                if units.contains(&unit.id) {
                    command_lines.push(format!(
                        "  tick {}: face {}\n",
                        scheduled.tick.raw(),
                        point_text(*direction)
                    ));
                }
            }
        }
    }
    text.push_str(&format!("commands {}\n", command_lines.len()));
    for line in &command_lines {
        text.push_str(line);
    }

    text
}

/// Одно событие строкой, без отступа и перевода строки. Открыта для
/// журнала событий MCP-сервера: там и в дампе события пишутся одинаково.
pub fn event_text(event: &WorldEvent) -> String {
    match event {
        WorldEvent::Shot(shot) => format!(
            "{} shot at {} from {} to {}",
            unit_name(shot.shooter),
            unit_name(shot.target),
            point_text(shot.from),
            point_text(shot.to)
        ),
        WorldEvent::Exploded(exploded) => format!(
            "shell of {} exploded at {}, radius {:?}",
            unit_name(exploded.shooter),
            point_text(exploded.position),
            exploded.radius
        ),
        WorldEvent::Hit(hit) => format!(
            "{} hit {} at {}, damage {}, {}, {}",
            unit_name(hit.shooter),
            unit_name(hit.target),
            point_text(hit.position),
            hit.strike.damage,
            armor_side_text(hit.strike.side),
            if hit.strike.is_pierced {
                "pierced"
            } else {
                "not pierced"
            }
        ),
        WorldEvent::ModuleBroken(broken) => format!(
            "{} lost its {}",
            unit_name(broken.unit),
            module_text(broken.module)
        ),
        WorldEvent::Died(died) => format!(
            "{} died, {} at {}",
            unit_name(died.unit),
            kind_text(died.kind),
            point_text(died.position)
        ),
    }
}

fn armor_side_text(side: ArmorSide) -> &'static str {
    match side {
        ArmorSide::Front => "front",
        ArmorSide::Side => "side",
        ArmorSide::Rear => "rear",
        ArmorSide::Top => "top",
    }
}

/// Выбитые модули и сколько тиков их чинить. `None`: все целы.
fn modules_text(modules: &Modules) -> Option<String> {
    let mut parts = Vec::new();
    for (module, ticks) in modules.broken() {
        parts.push(format!("{} ({ticks} ticks)", module_text(module)));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

/// Слово модуля. Его же показывает клиент.
pub fn module_text(module: Module) -> &'static str {
    match module {
        Module::Tracks => "tracks",
        Module::Engine => "engine",
        Module::Gun => "gun",
    }
}

/// Имя юнита в тексте: номер ячейки и поколение.
fn unit_name(id: UnitId) -> String {
    format!("unit {} gen {}", id.index, id.generation)
}

/// Слово вида юнита. Те же слова читает и пишет сценарий (`tools`),
/// поэтому функция открыта: второго списка слов нет.
pub fn kind_text(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Infantry => "infantry",
        UnitKind::Vehicle => "vehicle",
        UnitKind::Artillery => "artillery",
    }
}

/// Укрытие юнита от выстрелов с четырёх сторон света. `None`: открыт
/// отовсюду, печатать нечего.
fn cover_text(world: &World, unit: &Unit) -> Option<String> {
    let mut is_covered = false;
    let mut parts = Vec::new();
    // Откуда стреляют и куда летит: выстрел с +x летит в сторону −x.
    for (from, flight) in [
        ("+x", Vec2Fixed::from_ints(-1, 0)),
        ("-x", Vec2Fixed::from_ints(1, 0)),
        ("+y", Vec2Fixed::from_ints(0, -1)),
        ("-y", Vec2Fixed::from_ints(0, 1)),
    ] {
        let cover = unit_cover(world, unit, flight);
        let name = match cover {
            Cover::None => "none",
            Cover::Light => "light",
            Cover::Heavy => "heavy",
        };
        is_covered |= cover != Cover::None;
        parts.push(format!("{from} {name}"));
    }
    if is_covered {
        Some(parts.join(", "))
    } else {
        None
    }
}

/// Слово стороны. Те же слова читает и пишет сценарий, как и слова вида.
pub fn side_text(side: Side) -> &'static str {
    match side {
        Side::First => "first",
        Side::Second => "second",
    }
}

/// Слово режима. Те же слова читает и пишет сценарий, как и слова вида.
pub fn stance_text(stance: Stance) -> &'static str {
    match stance {
        Stance::Defensive => "defensive",
        Stance::HoldPosition => "hold_position",
        Stance::HoldFire => "hold_fire",
        Stance::Aggressive => "aggressive",
    }
}

/// Точка в скобках, координаты как их печатает `Fixed`.
fn point_text(point: Vec2Fixed) -> String {
    format!("({:?}, {:?})", point.x, point.y)
}

/// Где точка на карте: клетка или «вне карты».
fn place_text(world: &World, point: Vec2Fixed) -> String {
    match world.map.cell_at(point) {
        Some(cell) => format!("cell ({}, {})", cell.x, cell.y),
        None => "outside the map".to_string(),
    }
}

/// Чем юнит занят: состояние и, если он едет, куда.
fn activity_text(world: &World, unit: &Unit) -> String {
    let doing = match unit.state {
        // У стоящего и у едущего по приказу слова прежние, со времён,
        // когда состояния ещё не было.
        UnitState::Standing { .. } => return "standing".to_string(),
        UnitState::Moving => "moving".to_string(),
        UnitState::Returning { .. } => "returning".to_string(),
        UnitState::TakingCover { .. } => "taking cover".to_string(),
        UnitState::AttackMoving => "attack-moving".to_string(),
        UnitState::Attacking { target, .. } => format!("attacking {}", unit_name(target)),
    };
    let is_waiting = world.path_queue.waiting_units().contains(&unit.id);
    let doing = match (unit.state, unit.destination()) {
        (_, Some(destination)) => format!(
            "{doing} to {}, {}",
            point_text(destination),
            count_text(unit.path.len(), "path point")
        ),
        (UnitState::Moving, None) if is_waiting => "waiting for a path".to_string(),
        (_, None) if is_waiting => format!("{doing}, waiting for a path"),
        (_, None) => doing,
    };
    match unit.passing_target {
        Some(target) => format!("{doing}, firing at {}", unit_name(target)),
        None => doing,
    }
}

/// Строка о запросе пути, в котором ждёт юнит. Такой запрос не больше
/// чем один (правило из `invariants.rs`).
fn path_request_text(world: &World, unit: UnitId) -> String {
    let requests = world.path_queue.requests();
    for (index, waiting) in requests.iter().enumerate() {
        // Куда юнит поедет и с кем он ждёт.
        let found = match waiting {
            Waiting::Unit(request) if request.unit == unit => Some((request.target, String::new())),
            Waiting::Unit(_) => None,
            Waiting::Group(group) => {
                group
                    .members
                    .iter()
                    .find(|member| member.unit == unit)
                    .map(|member| {
                        let company = format!(" in a group of {}", group.members.len());
                        (member.place, company)
                    })
            }
        };
        if let Some((target, company)) = found {
            return format!(
                "path request {} of {}: to {}{company}{}\n",
                index + 1,
                requests.len(),
                point_text(target),
                search_text(world, index)
            );
        }
    }
    "path request none\n".to_string()
}

/// Добавка к строке запроса пути с номером `index` в очереди: сколько
/// клеток раскрыл начатый поиск. Начатый поиск бывает только у первого
/// запроса; для остальных и для неначатого это пустая строка.
fn search_text(world: &World, index: usize) -> String {
    if index != 0 {
        return String::new();
    }
    if world.path_queue.is_handing_out() {
        return ", handing out paths".to_string();
    }
    match world.path_queue.active_search_expanded() {
        Some(expanded) => format!(", searching, {expanded} cells expanded"),
        None => String::new(),
    }
}

/// Число со словом: `1 point`, `3 points`.
fn count_text(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::apply_commands;
    use crate::event::{Died, Hit, Shot, WorldEvent};
    use crate::fixed::Fixed;
    use crate::map::{CellCoord, Map};
    use crate::path_queue::{process_with_budget, process_with_limits};
    use crate::tick::Tick;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Ставит приказ «иди в точку» на тик `tick`.
    fn order(world: &mut World, tick: u32, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(Tick::from_raw(tick), Command::MoveTo { unit, target });
    }

    /// Первые три строки дампа: их нельзя написать в тесте заранее,
    /// хеш и состояние генератора берутся у самого мира.
    fn header(world: &World) -> String {
        format!(
            "sim v{}, tick {}\nhash {}\nrng 0x{:016x}\n",
            crate::SIM_VERSION,
            world.tick.raw(),
            world.hash(),
            world.rng.state()
        )
    }

    /// Юнит по идентификатору; в тестах он всегда есть.
    fn unit_of(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит есть")
    }

    #[test]
    fn empty_world() {
        let world = World::new(7, Map::new(4, 3));
        let expected = header(&world)
            + "map 4 x 3 cells\n\
               units 0\n\
               shells 0\n\
               wrecks 0\n\
               events 0\n\
               commands 0\n\
               path requests 0\n";
        assert_eq!(world_dump(&world), expected);
    }

    #[test]
    fn header_names_the_version_the_tick_the_hash_and_the_rng() {
        let mut world = World::new(7, Map::new(4, 3));
        world.step();
        world.step();
        let dump = world_dump(&world);
        let lines: Vec<&str> = dump.lines().collect();
        assert_eq!(lines[0], format!("sim v{}, tick 2", crate::SIM_VERSION));
        assert_eq!(lines[1], format!("hash {}", world.hash()));
        // Состояние генератора: `0x` и ровно 16 шестнадцатеричных цифр.
        assert_eq!(lines[2].len(), "rng 0x".len() + 16);
        assert!(lines[2].starts_with("rng 0x"));
    }

    #[test]
    fn world_with_a_moving_and_a_standing_unit() {
        let mut world = World::new(1, Map::new(8, 8));
        let mover = world.units.spawn(point(1, 1));
        let stander = world.units.spawn(point(-5, 6));
        order(&mut world, 0, mover, point(11, 1));
        order(&mut world, 100, stander, point(3, 3));
        // Четыре шага по четверти единицы вдоль x: из (1, 1) в (2, 1).
        for _ in 0..4 {
            world.step();
        }

        let expected = header(&world)
            + "map 8 x 8 cells\n\
               units 2\n\
               \x20 unit 0 gen 0: infantry at (2.0000, 1.0000), cell (1, 0), \
               moving to (11.0000, 1.0000), 1 path point, side first, health 40, stance defensive\n\
               \x20 unit 1 gen 0: infantry at (-5.0000, 6.0000), outside the map, standing, side first, health 40, stance defensive\n\
               shells 0\n\
               wrecks 0\n\
               events 0\n\
               commands 1\n\
               \x20 tick 100: move unit 1 gen 0 to (3.0000, 3.0000)\n\
               path requests 0\n";
        assert_eq!(world_dump(&world), expected);
    }

    #[test]
    fn several_path_points_are_counted_in_the_plural() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn(point(1, 1));
        world
            .units
            .get_mut(id)
            .expect("юнит есть")
            .drive_along(vec![point(3, 3), point(5, 3), point(7, 7)]);
        let dump = world_dump(&world);
        assert!(
            dump.contains("moving to (7.0000, 7.0000), 3 path points, side first, health 40, stance defensive\n"),
            "{dump}"
        );
    }

    #[test]
    fn every_state_has_its_own_words() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn(point(1, 1));
        let enemy = world.units.spawn(point(11, 11));
        let attacking = UnitState::Attacking {
            target: enemy,
            reason: crate::unit::AttackReason::Ordered,
        };
        let post = point(1, 1);
        for (state, words) in [
            (UnitState::Returning { post }, "returning"),
            (UnitState::TakingCover { post }, "taking cover"),
            (UnitState::AttackMoving, "attack-moving"),
            (attacking, "attacking unit 1 gen 0"),
        ] {
            let unit = world.units.get_mut(id).expect("юнит есть");
            unit.drive_along(vec![point(7, 7)]);
            unit.state = state;
            let text = activity_text(&world, unit_of(&world, id));
            let expected = format!("{words} to (7.0000, 7.0000), 1 path point");
            assert_eq!(text, expected);

            let unit = world.units.get_mut(id).expect("юнит есть");
            unit.path.clear();
            assert_eq!(activity_text(&world, unit_of(&world, id)), words);
            world.path_queue.add(crate::path_queue::PathRequest {
                unit: id,
                target: point(7, 7),
                after: Vec::new(),
            });
            let text = activity_text(&world, unit_of(&world, id));
            assert_eq!(text, format!("{words}, waiting for a path"));
            world.path_queue.forget_unit(id);
        }
    }

    #[test]
    fn moving_unit_with_a_passing_target_names_it() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn(point(1, 1));
        let enemy = world.units.spawn(point(1, 5));
        let unit = world.units.get_mut(id).expect("юнит есть");
        unit.drive_along(vec![point(7, 7)]);
        unit.passing_target = Some(enemy);
        assert_eq!(
            activity_text(&world, unit_of(&world, id)),
            "moving to (7.0000, 7.0000), 1 path point, firing at unit 1 gen 0"
        );
    }

    #[test]
    fn attack_commands_in_the_queue() {
        let mut world = World::new(1, Map::new(8, 8));
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        let tick = Tick::from_raw(4);
        let attack = Command::Attack {
            units: vec![first],
            target: second,
        };
        let attack_move = Command::AttackMove {
            units: vec![first, second],
            target: point(9, 9),
        };
        world.schedule_command(tick, attack);
        world.schedule_command(tick, attack_move);

        let dump = world_dump(&world);
        assert!(
            dump.contains(
                "  tick 4: group of 1 attacks unit 1 gen 0\n\
                 \x20 tick 4: attack-move group of 2 to (9.0000, 9.0000)\n"
            ),
            "{dump}"
        );
        let dump = unit_dump(&world, unit_of(&world, first));
        assert!(
            dump.contains(
                "  tick 4: attack unit 1 gen 0 with a group of 1\n\
                 \x20 tick 4: attack-move with a group of 2 to (9.0000, 9.0000)\n"
            ),
            "{dump}"
        );
        // Цели приказ не отдан, в её дампе только второй.
        let dump = unit_dump(&world, unit_of(&world, second));
        assert!(!dump.contains("attack unit"), "{dump}");
    }

    #[test]
    fn unit_waiting_for_a_path_and_its_request() {
        let mut world = World::new(1, Map::new(8, 8));
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        order(&mut world, 0, first, point(11, 1));
        order(&mut world, 0, second, point(11, 5));
        // Команды применены, но поиск ещё не начинался.
        apply_commands(&mut world);

        let dump = world_dump(&world);
        assert!(
            dump.contains(
                "units 2\n\
                 \x20 unit 0 gen 0: infantry at (1.0000, 1.0000), cell (0, 0), waiting for a path, side first, health 40, stance defensive\n\
                 \x20 unit 1 gen 0: infantry at (1.0000, 5.0000), cell (0, 2), waiting for a path, side first, health 40, stance defensive\n\
                 shells 0\n\
                 wrecks 0\n\
                 events 0\n\
                 commands 0\n\
                 path requests 2\n\
                 \x20 unit 0 gen 0 to (11.0000, 1.0000)\n\
                 \x20 unit 1 gen 0 to (11.0000, 5.0000)\n"
            ),
            "{dump}"
        );

        // Бюджета хватает на две клетки: поиск для первого запроса начат
        // и не окончен.
        process_with_budget(&mut world, 2);
        let dump = world_dump(&world);
        assert!(
            dump.contains(
                "path requests 2\n\
                 \x20 unit 0 gen 0 to (11.0000, 1.0000), searching, 2 cells expanded\n\
                 \x20 unit 1 gen 0 to (11.0000, 5.0000)\n"
            ),
            "{dump}"
        );
    }

    #[test]
    fn negative_and_fractional_coordinates() {
        let mut world = World::new(1, Map::new(8, 8));
        world.units.spawn(Vec2Fixed::new(
            Fixed::from_ratio(-1, 4),
            Fixed::from_ratio(5, 2),
        ));
        let dump = world_dump(&world);
        assert!(
            dump.contains(
                "  unit 0 gen 0: infantry at (-0.2500, 2.5000), outside the map, standing, side first, health 40, stance defensive\n"
            ),
            "{dump}"
        );
    }

    #[test]
    fn generation_of_a_reused_slot_is_printed() {
        let mut world = World::new(1, Map::new(8, 8));
        let dies = world.units.spawn(point(1, 1));
        world.units.mark_for_removal(dies);
        world.step();
        world.units.spawn(point(3, 3));
        let dump = world_dump(&world);
        assert!(
            dump.contains("  unit 0 gen 1: infantry at (3.0000, 3.0000)"),
            "{dump}"
        );
    }

    #[test]
    fn dumps_do_not_change_the_world() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn(point(1, 1));
        order(&mut world, 0, id, point(11, 1));
        world.step();
        let hash_before = world.hash();

        world_dump(&world);
        unit_dump(&world, unit_of(&world, id));

        assert_eq!(world.hash(), hash_before);
    }

    #[test]
    fn standing_unit_in_detail() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn(point(3, 5));
        // 3 и 5 в `raw`: умноженные на 2 в степени 32.
        assert_eq!(
            unit_dump(&world, unit_of(&world, id)),
            "unit 0 gen 0\n\
             kind infantry\n\
             position (3.0000, 5.0000), raw (12884901888, 21474836480)\n\
             heading (1.0000, 0.0000), raw (4294967296, 0)\n\
             aim (1.0000, 0.0000), raw (4294967296, 0)\n\
             speed 0.0000, raw 0\n\
             cell (1, 2), passable\n\
             side first\n\
             health 40 of 40\n\
             soldiers 1 of 1\n\
             reload 0 of 30 ticks\n\
             stance defensive\n\
             path 0 points\n\
             path request none\n\
             commands 0\n"
        );
    }

    #[test]
    fn world_names_the_kind_of_every_unit() {
        let mut world = World::new(1, Map::new(8, 8));
        world.units.spawn_kind(point(3, 3), UnitKind::Vehicle);
        world.units.spawn_kind(point(7, 3), UnitKind::Infantry);
        let dump = world_dump(&world);
        assert!(
            dump.contains(
                "units 2\n\
                 \x20 unit 0 gen 0: vehicle at (3.0000, 3.0000), cell (1, 1), standing, side first, health 300, stance defensive\n\
                 \x20 unit 1 gen 0: infantry at (7.0000, 3.0000), cell (3, 1), standing, side first, health 40, stance defensive\n"
            ),
            "{dump}"
        );
    }

    #[test]
    fn unit_in_detail_shows_kind_heading_and_speed() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn_kind(point(3, 5), UnitKind::Vehicle);
        // Курс на север и четверть единицы за тик: числа записаны руками,
        // чтобы точные значения `raw` были известны заранее.
        let unit = world.units.get_mut(id).expect("юнит есть");
        unit.heading = point(0, 1);
        unit.speed = Fixed::from_ratio(1, 4);

        let dump = unit_dump(&world, unit_of(&world, id));
        assert!(
            dump.starts_with(
                "unit 0 gen 0\n\
                 kind vehicle\n\
                 position (3.0000, 5.0000), raw (12884901888, 21474836480)\n\
                 heading (0.0000, 1.0000), raw (0, 4294967296)\n\
                 aim (1.0000, 0.0000), raw (4294967296, 0)\n\
                 speed 0.2500, raw 1073741824\n\
                 cell (1, 2), passable\n"
            ),
            "{dump}"
        );
    }

    #[test]
    fn shells_wrecks_events_and_reload_are_shown() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn_kind(point(3, 5), UnitKind::Vehicle);
        world.units.get_mut(id).expect("юнит есть").reload_left = 7;
        world.shells.push(crate::shell::Shell {
            position: point(1, 2),
            step: point(4, 0),
            side: Side::Second,
            ticks_left: 9,
            damage: 60,
            penetration: 100,
            shooter: id,
            lob: None,
        });
        world.wrecks.push(crate::wreck::Wreck {
            cell: crate::map::CellCoord { x: 2, y: 5 },
            heading: point(1, 0),
            disappears_at: Tick::from_raw(70),
        });
        world.events.push(WorldEvent::Shot(Shot {
            shooter: id,
            shooter_kind: UnitKind::Vehicle,
            target: id,
            from: point(3, 5),
            to: point(6, 7),
        }));
        world.events.push(WorldEvent::Hit(Hit {
            shooter: id,
            target: id,
            position: point(1, 2),
            flight: Some(point(1, 0)),
            strike: crate::armor::Strike {
                side: ArmorSide::Front,
                is_pierced: false,
                damage: 6,
            },
        }));
        world.events.push(WorldEvent::Died(Died {
            unit: id,
            kind: UnitKind::Vehicle,
            position: point(3, 5),
        }));
        let dump = world_dump(&world);
        let lines = "shells 1\n\
             \x20 at (1.0000, 2.0000), step (4.0000, 0.0000), side second, 9 ticks left, damage 60, penetration 100\n\
             wrecks 1\n\
             \x20 cell 2, 5, heading (1.0000, 0.0000), disappears at tick 70\n\
             events 3\n\
             \x20 unit 0 gen 0 shot at unit 0 gen 0 from (3.0000, 5.0000) to (6.0000, 7.0000)\n\
             \x20 unit 0 gen 0 hit unit 0 gen 0 at (1.0000, 2.0000), damage 6, front, not pierced\n\
             \x20 unit 0 gen 0 died, vehicle at (3.0000, 5.0000)\n";
        assert!(dump.contains(lines), "{dump}");
        let dump = unit_dump(&world, unit_of(&world, id));
        assert!(dump.contains("reload 7 of 120 ticks\n"), "{dump}");
    }

    #[test]
    fn lobbed_shell_and_its_explosion_are_shown() {
        let mut world = World::new(1, Map::new(8, 8));
        let shooter = world.units.spawn(point(3, 5));
        let radius = crate::fixed::Fixed::from_int(5);
        world.shells.push(crate::shell::Shell {
            position: point(1, 2),
            step: point(2, 0),
            side: Side::First,
            ticks_left: 9,
            damage: 60,
            penetration: 50,
            shooter,
            lob: Some(crate::lobbed::Lob {
                blast_radius: radius,
                flight_ticks: 12,
            }),
        });
        world
            .events
            .push(WorldEvent::Exploded(crate::event::Exploded {
                shooter,
                position: point(6, 7),
                radius,
            }));
        let dump = world_dump(&world);
        let line = "9 ticks left, damage 60, penetration 50, lobbed for 12 ticks, blast 5.0000\n";
        assert!(dump.contains(line), "{dump}");
        let line = "  shell of unit 0 gen 0 exploded at (6.0000, 7.0000), radius 5.0000\n";
        assert!(dump.contains(line), "{dump}");
    }

    #[test]
    fn stance_and_its_command_are_shown() {
        for (stance, word) in [
            (Stance::Defensive, "defensive"),
            (Stance::HoldPosition, "hold_position"),
            (Stance::HoldFire, "hold_fire"),
            (Stance::Aggressive, "aggressive"),
        ] {
            let mut world = World::new(1, Map::new(8, 8));
            let id = world.units.spawn(point(3, 3));
            let other = world.units.spawn(point(7, 3));
            world.units.get_mut(id).expect("юнит есть").stance = stance;
            let units = vec![id];
            world.schedule_command(Tick::from_raw(4), Command::SetStance { units, stance });

            let dump = world_dump(&world);
            let line = format!("health 40, stance {word}\n");
            assert!(dump.contains(&line), "{dump}");
            let line = format!("  tick 4: stance {word} for a group of 1\n");
            assert!(dump.contains(&line), "{dump}");

            let dump = unit_dump(&world, unit_of(&world, id));
            assert!(dump.contains(&format!("\nstance {word}\n")), "{dump}");
            let line = format!("commands 1\n  tick 4: stance {word}\n");
            assert!(dump.contains(&line), "{dump}");
            let dump = unit_dump(&world, unit_of(&world, other));
            assert!(dump.contains("commands 0\n"), "{dump}");
        }
    }

    #[test]
    fn broken_modules_are_shown_and_intact_ones_are_not() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.create_unit(point(3, 3), UnitKind::Vehicle, Side::First);
        assert!(!world_dump(&world).contains("broken"));
        assert!(!unit_dump(&world, unit_of(&world, id)).contains("broken"));

        let unit = world.units.get_mut(id).expect("юнит есть");
        unit.modules.break_module(Module::Tracks, 540);
        unit.modules.break_module(Module::Gun, 7);
        let event = crate::event::ModuleBroken {
            unit: id,
            module: Module::Gun,
        };
        world.events.push(WorldEvent::ModuleBroken(event));
        let modules = "broken tracks (540 ticks), gun (7 ticks)\n";
        let dump = world_dump(&world);
        assert!(
            dump.contains(&format!("stance defensive, {modules}")),
            "{dump}"
        );
        assert!(dump.contains("unit 0 gen 0 lost its gun\n"), "{dump}");
        let dump = unit_dump(&world, unit_of(&world, id));
        assert!(dump.contains(&format!("\n{modules}")), "{dump}");
    }

    #[test]
    fn side_and_health_are_shown() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.create_unit(point(3, 5), UnitKind::Vehicle, Side::Second);
        world.units.get_mut(id).expect("юнит есть").health = 120;

        let dump = world_dump(&world);
        assert!(
            dump.contains("standing, side second, health 120, stance defensive\n"),
            "{dump}"
        );
        let dump = unit_dump(&world, unit_of(&world, id));
        assert!(
            dump.contains("\nside second\nhealth 120 of 300\n"),
            "{dump}"
        );
        // Машина не отряд: строки о бойцах нет.
        assert!(!dump.contains("soldiers"), "{dump}");
    }

    #[test]
    fn soldiers_of_a_wounded_squad_are_shown() {
        let mut world = World::new(1, Map::new(8, 8));
        world.game_data.infantry.squad = Some(5);
        let id = world.units.spawn(point(3, 5));
        world.units.get_mut(id).expect("юнит есть").health = 32;
        let dump = unit_dump(&world, unit_of(&world, id));
        assert!(
            dump.contains("\nhealth 32 of 40\nsoldiers 4 of 5\n"),
            "{dump}"
        );
    }

    #[test]
    fn side_words_are_the_ones_the_scenario_reads() {
        assert_eq!(side_text(Side::First), "first");
        assert_eq!(side_text(Side::Second), "second");
    }

    #[test]
    fn kind_words_are_the_ones_the_scenario_reads() {
        assert_eq!(kind_text(UnitKind::Infantry), "infantry");
        assert_eq!(kind_text(UnitKind::Vehicle), "vehicle");
        assert_eq!(kind_text(UnitKind::Artillery), "artillery");
    }

    #[test]
    fn unit_with_a_path_lists_every_point() {
        let mut world = World::new(1, Map::new(8, 8));
        let id = world.units.spawn(point(1, 1));
        world
            .units
            .get_mut(id)
            .expect("юнит есть")
            .drive_along(vec![point(3, 3), point(7, 7)]);
        let dump = unit_dump(&world, unit_of(&world, id));
        assert!(
            dump.contains(
                "path 2 points\n\
                 \x20 (3.0000, 3.0000)\n\
                 \x20 (7.0000, 7.0000)\n\
                 path request none\n"
            ),
            "{dump}"
        );

        world
            .units
            .get_mut(id)
            .expect("юнит есть")
            .drive_along(vec![point(3, 3)]);
        let dump = unit_dump(&world, unit_of(&world, id));
        assert!(
            dump.contains("path 1 point\n  (3.0000, 3.0000)\n"),
            "{dump}"
        );
    }

    #[test]
    fn unit_in_a_wall_and_unit_outside_the_map() {
        let mut map = Map::new(8, 8);
        map.set_passable(CellCoord { x: 1, y: 2 }, false);
        let mut world = World::new(1, map);
        let in_wall = world.units.spawn(point(3, 5));
        let outside = world.units.spawn(point(-1, 5));

        let dump = unit_dump(&world, unit_of(&world, in_wall));
        assert!(dump.contains("\ncell (1, 2), impassable\n"), "{dump}");
        let dump = unit_dump(&world, unit_of(&world, outside));
        assert!(dump.contains("\noutside the map\n"), "{dump}");
    }

    #[test]
    fn unit_with_a_path_request_shows_its_place_in_the_queue() {
        let mut world = World::new(1, Map::new(8, 8));
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        order(&mut world, 0, first, point(11, 1));
        order(&mut world, 0, second, point(11, 5));
        apply_commands(&mut world);
        process_with_budget(&mut world, 2);

        let dump = unit_dump(&world, unit_of(&world, first));
        assert!(
            dump.contains(
                "\npath request 1 of 2: to (11.0000, 1.0000), searching, 2 cells expanded\n"
            ),
            "{dump}"
        );
        let dump = unit_dump(&world, unit_of(&world, second));
        assert!(
            dump.contains("\npath request 2 of 2: to (11.0000, 5.0000)\n"),
            "{dump}"
        );
    }

    #[test]
    fn unit_shows_only_its_own_commands() {
        let mut world = World::new(1, Map::new(8, 8));
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        order(&mut world, 50, first, point(5, 5));
        order(&mut world, 100, second, point(3, 3));
        order(&mut world, 200, first, point(7, 1));

        let dump = unit_dump(&world, unit_of(&world, first));
        assert!(
            dump.ends_with(
                "commands 2\n\
                 \x20 tick 50: move to (5.0000, 5.0000)\n\
                 \x20 tick 200: move to (7.0000, 1.0000)\n"
            ),
            "{dump}"
        );
        let dump = unit_dump(&world, unit_of(&world, second));
        assert!(
            dump.ends_with("commands 1\n  tick 100: move to (3.0000, 3.0000)\n"),
            "{dump}"
        );
    }

    #[test]
    fn group_command_is_one_line_in_the_world_and_in_each_member() {
        let mut world = World::new(1, Map::new(8, 8));
        let first = world.units.spawn(point(1, 1));
        let second = world.units.spawn(point(1, 5));
        let outsider = world.units.spawn(point(5, 1));
        world.schedule_command(
            Tick::from_raw(40),
            Command::MoveGroup {
                units: vec![second, first],
                target: point(6, 6),
            },
        );

        let dump = world_dump(&world);
        assert!(
            dump.contains(
                "commands 1\n\
                 \x20 tick 40: move group of 2 (unit 1 gen 0, unit 0 gen 0) \
                 to (6.0000, 6.0000)\n"
            ),
            "{dump}"
        );

        let dump = unit_dump(&world, unit_of(&world, first));
        assert!(
            dump.ends_with("commands 1\n  tick 40: move with a group of 2 to (6.0000, 6.0000)\n"),
            "{dump}"
        );
        let dump = unit_dump(&world, unit_of(&world, outsider));
        assert!(dump.ends_with("commands 0\n"), "{dump}");
    }

    #[test]
    fn spawn_command_is_a_line_in_the_world_and_in_no_unit() {
        let mut world = World::new(1, Map::new(8, 8));
        let bystander = world.units.spawn(point(1, 1));
        world.schedule_command(
            Tick::from_raw(12),
            Command::SpawnUnit {
                kind: UnitKind::Vehicle,
                side: Side::First,
                position: point(10, 4),
            },
        );
        world.schedule_command(
            Tick::from_raw(12),
            Command::SpawnUnit {
                kind: UnitKind::Infantry,
                side: Side::Second,
                position: point(3, 4),
            },
        );

        let dump = world_dump(&world);
        assert!(
            dump.contains(
                "commands 2\n\
                 \x20 tick 12: spawn vehicle at (10.0000, 4.0000), side first\n\
                 \x20 tick 12: spawn infantry at (3.0000, 4.0000), side second\n"
            ),
            "{dump}"
        );

        let dump = unit_dump(&world, unit_of(&world, bystander));
        assert!(dump.ends_with("commands 0\n"), "{dump}");
    }

    #[test]
    fn group_request_is_one_line_at_every_stage() {
        let mut world = World::new(1, Map::new(16, 16));
        let first = world.units.spawn(point(3, 3));
        let second = world.units.spawn(point(3, 6));
        world.schedule_command(
            Tick::ZERO,
            Command::MoveGroup {
                units: vec![first, second],
                target: point(25, 25),
            },
        );
        apply_commands(&mut world);

        let line = "path requests 1\n  group of 2 to (25.0000, 25.0000)";
        let dump = world_dump(&world);
        assert!(dump.contains(&format!("{line}\n")), "{dump}");
        assert_eq!(dump.matches("waiting for a path").count(), 2, "{dump}");

        process_with_limits(&mut world, 2, 0);
        let dump = world_dump(&world);
        let searching = format!("{line}, searching, 2 cells expanded\n");
        assert!(dump.contains(&searching), "{dump}");
        let dump = unit_dump(&world, unit_of(&world, second));
        assert!(dump.contains("\npath request 1 of 1: to ("), "{dump}");
        assert!(
            dump.contains(") in a group of 2, searching, 2 cells expanded\n"),
            "{dump}"
        );

        // Первый путь получил, второй ждёт.
        process_with_limits(&mut world, u32::MAX, 1);
        let dump = world_dump(&world);
        assert!(
            dump.contains("  group of 1 to (25.0000, 25.0000), handing out paths\n"),
            "{dump}"
        );
        let dump = unit_dump(&world, unit_of(&world, first));
        assert!(dump.contains("\npath request none\n"), "{dump}");
    }
}
