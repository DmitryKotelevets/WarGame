//! Команды и очередь команд.
//!
//! Команда это единственный способ изменить мир снаружи. Игрок, ИИ,
//! реплей и, в будущем, сеть не трогают юниты напрямую: они ставят
//! команду в очередь на номер тика. Командой юниты и создаются
//! (`SpawnUnit`, правила в `spawn.rs`). Поэтому прогон целиком описывается
//! сидом и списком команд с тиками, а это и есть реплей.
//!
//! Команда применяется в начале того `step()`, который считает её тик.
//! Очередь лежит в `World` и входит в хеш: уже отданные приказы
//! определяют будущее мира так же, как позиции юнитов.
//!
//! Очередь это `Vec`, всегда отсортированный по тику. Команды одного
//! тика стоят в том порядке, в котором их поставили: порядок применения
//! это часть правил игры, и он не должен зависеть от случая.

use crate::attack::order_attack;
use crate::facing::order_face;
use crate::formation::{assign_places, formation_points};
use crate::game_data::{GameData, set_game_data};
use crate::group_request::{GroupMember, GroupRequest};
use crate::hash::StateHasher;
use crate::path_queue::PathRequest;
use crate::spawn::spawn_unit;
use crate::stance::{Stance, set_stance};
use crate::tick::Tick;
use crate::unit::{Side, UNIT_RADIUS, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::wall_push::push_out_of_walls;
use crate::world::World;

/// Приказ, меняющий мир.
///
/// `Copy` у команды нет: в групповом приказе лежит список, а список
/// копируется только явно, через `clone()`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    /// «Иди в точку»: юнит `unit` получает путь до точки `target`.
    MoveTo { unit: UnitId, target: Vec2Fixed },
    /// «Идите в точку» для группы: каждый юнит из `units` получает своё
    /// место вокруг точки `target` и путь до него. Места считает сама
    /// симуляция (`formation.rs`) в момент применения приказа: в очереди
    /// и в реплее лежит один приказ, а не его следствия.
    ///
    /// Порядок списка на результат не влияет, но в хеш входит. Юнит,
    /// которого уже нет, и повтор в списке пропускаются.
    MoveGroup {
        units: Vec<UnitId>,
        target: Vec2Fixed,
    },
    /// «Атакуйте этого»: каждый юнит едет за целью и встаёт на дальности
    /// своего оружия. Своих, себя и того, кого уже нет, не атакуют:
    /// приказ пропускается, как и у безоружного. Правила в `attack.rs`.
    Attack { units: Vec<UnitId>, target: UnitId },
    /// «Идите с атакой»: как `MoveGroup`, но юнит встаёт, когда враг
    /// оказался на дальности, и едет дальше, когда врагов не осталось.
    AttackMove {
        units: Vec<UnitId>,
        target: Vec2Fixed,
    },
    /// «Создать юнит» вида `kind` стороны `side` в точке `position`. Правила (плохая
    /// точка, занятая точка) описаны в `spawn.rs`.
    ///
    /// Номера нового юнита в команде нет: его выдаёт хранилище в момент
    /// применения. Он определён однозначно (первая свободная ячейка),
    /// поэтому прогон с такой командой повторяется точно.
    SpawnUnit {
        kind: UnitKind,
        side: Side,
        position: Vec2Fixed,
    },
    /// «Заменить параметры юнитов и оружия»: так в мир попадает файл,
    /// который поправили во время игры. Правила в `game_data.rs`.
    ///
    /// `Box` хранит параметры отдельно, а в команде лежит только адрес:
    /// иначе каждая команда, и короткий `MoveTo` тоже, занимала бы
    /// столько же места, сколько все параметры игры.
    SetGameData(Box<GameData>),
    /// «Ведите себя так»: юниты получают режим `stance`. Приказ, который
    /// они выполняют, не отменяется. Правила в `stance.rs`.
    SetStance { units: Vec<UnitId>, stance: Stance },
    /// «Стойте лицом туда»: юниты доворачивают корпус вдоль `direction`,
    /// когда стоят. Это направление, а не точка; длина не важна, нулевое
    /// пропускается. Правила в `facing.rs`.
    ///
    /// «Ехать с курсом» это приказ ехать и за ним `Face` на том же тике.
    /// В обратном порядке курс пропадёт: приказ ехать его стирает.
    Face {
        units: Vec<UnitId>,
        direction: Vec2Fixed,
    },
}

/// Команда вместе с тиком, на котором её нужно применить.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScheduledCommand {
    pub tick: Tick,
    pub command: Command,
}

/// Очередь команд, ждущих своего тика.
pub struct CommandQueue {
    /// Отсортированы по тику; команды одного тика стоят в порядке
    /// постановки. Поле закрыто, чтобы этот порядок нельзя было нарушить
    /// снаружи.
    scheduled: Vec<ScheduledCommand>,
}

impl CommandQueue {
    /// Пустая очередь.
    pub fn new() -> CommandQueue {
        CommandQueue {
            scheduled: Vec::new(),
        }
    }

    /// Сколько команд ждёт.
    pub fn len(&self) -> usize {
        self.scheduled.len()
    }

    /// Команд нет совсем.
    pub fn is_empty(&self) -> bool {
        self.scheduled.is_empty()
    }

    /// Команды в порядке применения: по тику, внутри тика в порядке
    /// постановки. Только для чтения (отладочный дамп мира).
    pub fn scheduled(&self) -> &[ScheduledCommand] {
        &self.scheduled
    }

    /// Ставит команду на тик `tick`.
    ///
    /// Очередь не знает, какой тик сейчас. Что тик ещё не прошёл,
    /// проверяет `World::schedule_command`: снаружи команды ставятся
    /// через него.
    pub fn schedule(&mut self, tick: Tick, command: Command) {
        // Место вставки: перед первой командой с более поздним тиком.
        // Значит, после всех команд того же тика, поставленных раньше.
        let mut position = self.scheduled.len();
        for (index, existing) in self.scheduled.iter().enumerate() {
            if existing.tick > tick {
                position = index;
                break;
            }
        }
        self.scheduled
            .insert(position, ScheduledCommand { tick, command });
    }

    /// Забирает из очереди команды тика `tick` в порядке постановки.
    ///
    /// Вызывается каждый тик, поэтому команд с тиком меньше `tick`
    /// в очереди быть не может. Если такая нашлась, тик был пропущен
    /// и команда осталась бы в очереди навсегда: это паника.
    pub fn take_due(&mut self, tick: Tick) -> Vec<Command> {
        // Очередь отсортирована, поэтому нужные команды стоят в начале.
        let mut due_count = 0;
        for scheduled in &self.scheduled {
            if scheduled.tick < tick {
                panic!("CommandQueue::take_due: command was not applied on its tick");
            }
            if scheduled.tick > tick {
                break;
            }
            due_count += 1;
        }

        let mut due = Vec::new();
        for scheduled in self.scheduled.drain(..due_count) {
            due.push(scheduled.command);
        }
        due
    }

    /// Записывает очередь в хеш мира.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        // Разбор на поля целиком: новое поле или новый вариант команды
        // без строки в хеше не скомпилируется (то же в `Unit::hash_into`).
        let CommandQueue { scheduled } = self;

        let command_count = match u64::try_from(scheduled.len()) {
            Ok(count) => count,
            Err(_) => panic!("CommandQueue: command count does not fit in u64"),
        };
        hasher.write_u64(command_count);

        for scheduled_command in scheduled {
            // Разбор по ссылке: команду со списком внутри нельзя просто
            // скопировать из очереди, да и незачем.
            let ScheduledCommand { tick, command } = scheduled_command;
            hasher.write_u32(tick.raw());
            match command {
                Command::MoveTo { unit, target } => {
                    // Номер варианта. Он часть формата хеша: у нового
                    // варианта будет свой номер, старые не меняются.
                    hasher.write_u8(0);
                    let UnitId { index, generation } = *unit;
                    let Vec2Fixed { x, y } = *target;
                    hasher.write_u32(index);
                    hasher.write_u32(generation);
                    hasher.write_i64(x.raw());
                    hasher.write_i64(y.raw());
                }
                Command::MoveGroup { units, target } => {
                    hasher.write_u8(1);
                    hash_units(units, hasher);
                    let Vec2Fixed { x, y } = *target;
                    hasher.write_i64(x.raw());
                    hasher.write_i64(y.raw());
                }
                Command::SpawnUnit {
                    kind,
                    side,
                    position,
                } => {
                    hasher.write_u8(2);
                    // Номера видов те же, что в `Unit::hash_into`.
                    match kind {
                        UnitKind::Infantry => hasher.write_u8(0),
                        UnitKind::Vehicle => hasher.write_u8(1),
                        UnitKind::Artillery => hasher.write_u8(2),
                    }
                    side.hash_into(hasher);
                    let Vec2Fixed { x, y } = *position;
                    hasher.write_i64(x.raw());
                    hasher.write_i64(y.raw());
                }
                Command::SetGameData(game_data) => {
                    hasher.write_u8(3);
                    game_data.hash_into(hasher);
                }
                Command::Attack { units, target } => {
                    hasher.write_u8(4);
                    hash_units(units, hasher);
                    let UnitId { index, generation } = *target;
                    hasher.write_u32(index);
                    hasher.write_u32(generation);
                }
                Command::AttackMove { units, target } => {
                    hasher.write_u8(5);
                    hash_units(units, hasher);
                    let Vec2Fixed { x, y } = *target;
                    hasher.write_i64(x.raw());
                    hasher.write_i64(y.raw());
                }
                Command::SetStance { units, stance } => {
                    hasher.write_u8(6);
                    hash_units(units, hasher);
                    stance.hash_into(hasher);
                }
                Command::Face { units, direction } => {
                    hasher.write_u8(7);
                    hash_units(units, hasher);
                    let Vec2Fixed { x, y } = *direction;
                    hasher.write_i64(x.raw());
                    hasher.write_i64(y.raw());
                }
            }
        }
    }

    /// Проверяет правила, верные для любой исправной очереди после шага.
    /// Нарушение это паника с названием правила. `current_tick` это
    /// `World::tick`: очередь сама не знает, какой тик сейчас.
    /// Вызывает её `check_invariants` из `invariants.rs`.
    pub fn check_invariants(&self, current_tick: Tick) {
        let CommandQueue { scheduled } = self;

        // Правило 5: очередь отсортирована по тику. На это рассчитывает
        // `take_due`: он смотрит только в начало очереди. Равные тики
        // у соседей допустимы: это команды одного тика.
        for pair in scheduled.windows(2) {
            if pair[0].tick > pair[1].tick {
                panic!(
                    "invariant violated: command queue is not sorted by tick \
                     ({:?} stands before {:?})",
                    pair[0].tick, pair[1].tick
                );
            }
        }

        // Правило 6: команд на уже посчитанный тик нет. Такая команда
        // не выполнилась бы никогда.
        for scheduled_command in scheduled {
            if scheduled_command.tick < current_tick {
                panic!(
                    "invariant violated: command for a past tick is still queued \
                     (command tick {:?}, current tick {current_tick:?})",
                    scheduled_command.tick
                );
            }
        }
    }
}

/// `CommandQueue::default()` это пустая очередь (требует clippy рядом
/// с `new()` без аргументов).
impl Default for CommandQueue {
    fn default() -> CommandQueue {
        CommandQueue::new()
    }
}

/// Записывает в хеш список юнитов приказа. Сначала их число: иначе конец
/// списка нельзя было бы отличить от того, что идёт за ним.
fn hash_units(units: &[UnitId], hasher: &mut StateHasher) {
    let unit_count = match u64::try_from(units.len()) {
        Ok(count) => count,
        Err(_) => panic!("CommandQueue: group size does not fit in u64"),
    };
    hasher.write_u64(unit_count);
    for unit in units {
        let UnitId { index, generation } = *unit;
        hasher.write_u32(index);
        hasher.write_u32(generation);
    }
}

/// Система: применяет команды текущего тика. Первая в `World::step()`.
pub fn apply_commands(world: &mut World) {
    let due = world.commands.take_due(world.tick);
    for command in due {
        match command {
            Command::MoveTo { unit, target } => match world.units.get_mut(unit) {
                Some(found) => {
                    // Путь считает очередь запросов (`path_queue.rs`),
                    // а не сама команда: работа поиска на тик ограничена.
                    // Прежний путь отменяется сразу: пока новый не готов,
                    // юнит стоит, и поиск идёт от места, где он стоит.
                    found.drive_along(Vec::new());
                    // Приказ личный: из группы юнит вышел.
                    found.group_order = None;
                    // Курс относился к прежнему приказу (`facing.rs`).
                    found.facing = None;
                    // Вплотную к стене корпус не встанет: точка
                    // отодвигается, иначе юнит ехал бы в неё вечно.
                    let target = push_out_of_walls(&world.map, target, UNIT_RADIUS);
                    world.path_queue.add(PathRequest {
                        unit,
                        target,
                        after: Vec::new(),
                    });
                }
                None => {
                    // Юнита уже нет: он погиб между приказом и его тиком.
                    // Это обычный случай, а не ошибка, команда пропускается.
                }
            },
            Command::MoveGroup { units, target } => {
                move_group(world, &units, target, UnitState::Moving);
            }
            Command::Attack { units, target } => order_attack(world, &units, target),
            Command::AttackMove { units, target } => {
                move_group(world, &units, target, UnitState::AttackMoving);
            }
            Command::SpawnUnit {
                kind,
                side,
                position,
            } => spawn_unit(world, kind, side, position),
            // `*` достаёт параметры из `Box`: дальше ими владеет мир.
            Command::SetGameData(game_data) => set_game_data(world, *game_data),
            Command::SetStance { units, stance } => set_stance(world, &units, stance),
            Command::Face { units, direction } => order_face(world, &units, direction),
        }
    }
}

/// Применяет групповой приказ: каждому живому юниту из списка своё
/// место вокруг `target` и один запрос пути на всю группу. `state` это
/// состояние в дороге: ехать просто или с атакой.
fn move_group(world: &mut World, units: &[UnitId], target: Vec2Fixed, state: UnitState) {
    // Кто едет и откуда. Погибшие между приказом и его тиком
    // пропускаются, как у `MoveTo`; повтор в списке тоже: второго места
    // юниту не нужно.
    let mut members: Vec<(UnitId, Vec2Fixed)> = Vec::new();
    for &id in units {
        let unit = match world.units.get(id) {
            Some(unit) => unit,
            None => continue,
        };
        let is_repeat = members.iter().any(|(member, _)| *member == id);
        if is_repeat {
            continue;
        }
        members.push((id, unit.position));
    }
    // По порядку номеров: результат приказа не зависит от того,
    // в каком порядке юниты перечислены в списке.
    members.sort_by_key(|(id, _)| id.index);

    if members.is_empty() {
        return;
    }

    // Номер приказа, по которому юниты группы узнают друг друга
    // (`place_swap.rs`). Одному меняться не с кем: его приказ не отличается
    // от `MoveTo`.
    let group_order = if members.len() >= 2 {
        let number = world.next_group_order;
        world.next_group_order = match number.checked_add(1) {
            Some(next) => next,
            None => panic!("move_group: group order numbers ran out"),
        };
        Some(number)
    } else {
        None
    };

    let places = formation_points(&world.map, target, members.len());
    let assigned = assign_places(&members, &places);

    let mut group_members = Vec::new();
    for (number, (id, _)) in members.iter().enumerate() {
        let unit = match world.units.get_mut(*id) {
            Some(unit) => unit,
            None => panic!("move_group: {id:?} was in the world a moment ago"),
        };
        // Как у `MoveTo`: прежний путь отменяется, новый считает очередь
        // запросов.
        unit.drive_along(Vec::new());
        unit.state = state;
        unit.group_order = group_order;
        unit.facing = None;
        group_members.push(GroupMember {
            unit: *id,
            place: assigned[number],
        });
    }

    // Групповой поиск идёт от первого места строя. Если точка приказа
    // проходима, это она сама. Если игрок показал на стену, это ближнее
    // к точке свободное место: от клетки в стене поиск никуда бы
    // не дошёл.
    let search_from = places[0];
    if world.map.cell_at(search_from).is_some() {
        world.path_queue.add_group(GroupRequest {
            target: search_from,
            members: group_members,
        });
    } else {
        // Вне карты сетки нет, вести поиск не от чего: каждый сам
        // (временное правило, см. `unit_path.rs`).
        for member in group_members {
            world.path_queue.add(PathRequest {
                unit: member.unit,
                target: member.place,
                after: Vec::new(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{CellCoord, Map};
    use crate::path_queue::Waiting;

    /// Команда «иди в точку» для коротких записей в тестах.
    fn move_to(unit: UnitId, x: i32, y: i32) -> Command {
        Command::MoveTo {
            unit,
            target: Vec2Fixed::from_ints(x, y),
        }
    }

    /// Идентификатор, который никому не выдавался: у очереди нет
    /// хранилища, ей всё равно, существует ли юнит.
    fn some_id() -> UnitId {
        UnitId {
            index: 0,
            generation: 0,
        }
    }

    #[test]
    fn scheduled_lists_commands_in_the_order_they_will_be_applied() {
        let mut queue = CommandQueue::new();
        queue.schedule(Tick::from_raw(5), move_to(some_id(), 1, 1));
        queue.schedule(Tick::from_raw(2), move_to(some_id(), 2, 2));
        queue.schedule(Tick::from_raw(5), move_to(some_id(), 3, 3));
        // По тику, а команды одного тика в порядке постановки.
        assert_eq!(
            queue.scheduled(),
            &[
                ScheduledCommand {
                    tick: Tick::from_raw(2),
                    command: move_to(some_id(), 2, 2),
                },
                ScheduledCommand {
                    tick: Tick::from_raw(5),
                    command: move_to(some_id(), 1, 1),
                },
                ScheduledCommand {
                    tick: Tick::from_raw(5),
                    command: move_to(some_id(), 3, 3),
                },
            ]
        );
    }

    #[test]
    fn new_queue_is_empty() {
        let queue = CommandQueue::new();
        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);
    }

    #[test]
    fn take_due_returns_only_commands_of_that_tick() {
        let mut queue = CommandQueue::new();
        queue.schedule(Tick::from_raw(1), move_to(some_id(), 1, 1));
        queue.schedule(Tick::from_raw(2), move_to(some_id(), 2, 2));

        // На тик 0 команд нет, очередь не тронута.
        assert_eq!(queue.take_due(Tick::ZERO), Vec::new());
        assert_eq!(queue.len(), 2);

        // Команда тика 1 выдана и убрана, команда тика 2 осталась.
        assert_eq!(
            queue.take_due(Tick::from_raw(1)),
            vec![move_to(some_id(), 1, 1)]
        );
        assert_eq!(queue.len(), 1);

        assert_eq!(
            queue.take_due(Tick::from_raw(2)),
            vec![move_to(some_id(), 2, 2)]
        );
        assert!(queue.is_empty());
    }

    #[test]
    fn commands_come_out_by_tick_then_by_scheduling_order() {
        let mut queue = CommandQueue::new();
        // Поставлены вперемешку: тики 5, 2, 5, 3.
        queue.schedule(Tick::from_raw(5), move_to(some_id(), 10, 0));
        queue.schedule(Tick::from_raw(2), move_to(some_id(), 20, 0));
        queue.schedule(Tick::from_raw(5), move_to(some_id(), 30, 0));
        queue.schedule(Tick::from_raw(3), move_to(some_id(), 40, 0));

        assert_eq!(
            queue.take_due(Tick::from_raw(2)),
            vec![move_to(some_id(), 20, 0)]
        );
        assert_eq!(
            queue.take_due(Tick::from_raw(3)),
            vec![move_to(some_id(), 40, 0)]
        );
        // Две команды одного тика: первой идёт та, что поставлена раньше.
        assert_eq!(
            queue.take_due(Tick::from_raw(5)),
            vec![move_to(some_id(), 10, 0), move_to(some_id(), 30, 0)]
        );
        assert!(queue.is_empty());
    }

    #[test]
    #[should_panic(expected = "command was not applied on its tick")]
    fn take_due_panics_on_an_overdue_command() {
        let mut queue = CommandQueue::new();
        queue.schedule(Tick::from_raw(1), move_to(some_id(), 1, 1));
        // Тик 1 пропущен: команда осталась бы в очереди навсегда.
        queue.take_due(Tick::from_raw(2));
    }

    #[test]
    fn healthy_queues_pass_the_invariant_check() {
        // Пустая.
        let mut queue = CommandQueue::new();
        queue.check_invariants(Tick::from_raw(10));

        // Поставлены вперемешку, две на один тик.
        queue.schedule(Tick::from_raw(5), move_to(some_id(), 1, 0));
        queue.schedule(Tick::from_raw(3), move_to(some_id(), 2, 0));
        queue.schedule(Tick::from_raw(5), move_to(some_id(), 3, 0));
        queue.check_invariants(Tick::ZERO);
    }

    #[test]
    #[should_panic(expected = "invariant violated: command queue is not sorted by tick")]
    fn invariant_check_catches_an_unsorted_queue() {
        // `schedule` всегда вставляет на своё место, поэтому тест
        // собирает очередь с тиками (5, 2) в обход него.
        let queue = CommandQueue {
            scheduled: vec![
                ScheduledCommand {
                    tick: Tick::from_raw(5),
                    command: move_to(some_id(), 1, 0),
                },
                ScheduledCommand {
                    tick: Tick::from_raw(2),
                    command: move_to(some_id(), 2, 0),
                },
            ],
        };
        queue.check_invariants(Tick::ZERO);
    }

    #[test]
    #[should_panic(expected = "invariant violated: command for a past tick is still queued")]
    fn invariant_check_catches_an_overdue_command() {
        let mut queue = CommandQueue::new();
        queue.schedule(Tick::from_raw(3), move_to(some_id(), 1, 0));
        // Сейчас тик 4: тик 3 уже посчитан, команда не выполнится никогда.
        queue.check_invariants(Tick::from_raw(4));
    }

    #[test]
    fn command_for_the_current_tick_passes_the_invariant_check() {
        let mut queue = CommandQueue::new();
        queue.schedule(Tick::from_raw(3), move_to(some_id(), 1, 0));
        // Тик 3 ещё не посчитан: команду применит ближайший шаг.
        queue.check_invariants(Tick::from_raw(3));
    }

    #[test]
    fn move_command_is_applied_on_its_tick() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.schedule_command(Tick::from_raw(3), move_to(id, 7, -8));

        // Шаги, считающие тики 0, 1 и 2: команда ещё ждёт.
        for _ in 0..3 {
            world.step();
            let unit = world.units.get(id).expect("юнит никто не удалял");
            assert_eq!(unit.destination(), None);
        }
        assert_eq!(world.commands.len(), 1);

        // Шаг, считающий тик 3.
        world.step();
        let unit = world.units.get(id).expect("юнит никто не удалял");
        assert_eq!(unit.destination(), Some(Vec2Fixed::from_ints(7, -8)));
        assert!(world.commands.is_empty());
    }

    #[test]
    fn command_for_the_current_tick_is_applied_by_the_next_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.step();
        world.schedule_command(world.tick, move_to(id, 1, 2));

        world.step();

        let unit = world.units.get(id).expect("юнит никто не удалял");
        assert_eq!(unit.destination(), Some(Vec2Fixed::from_ints(1, 2)));
    }

    #[test]
    fn later_command_of_the_same_tick_wins() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.schedule_command(Tick::ZERO, move_to(id, 1, 1));
        world.schedule_command(Tick::ZERO, move_to(id, 2, 2));

        world.step();

        let unit = world.units.get(id).expect("юнит никто не удалял");
        assert_eq!(unit.destination(), Some(Vec2Fixed::from_ints(2, 2)));
    }

    #[test]
    fn new_command_replaces_the_old_target() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.schedule_command(Tick::ZERO, move_to(id, 1, 1));
        world.schedule_command(Tick::from_raw(1), move_to(id, 2, 2));

        world.step();
        world.step();

        let unit = world.units.get(id).expect("юнит никто не удалял");
        assert_eq!(unit.destination(), Some(Vec2Fixed::from_ints(2, 2)));
    }

    #[test]
    fn command_for_a_missing_unit_is_skipped() {
        let mut world = World::new(0, Map::new(8, 8));
        let bystander = world.units.spawn(Vec2Fixed::from_ints(5, 5));
        // Юнит родился и погиб: его ячейку займёт новый с поколением 1.
        let dead = world.units.spawn(Vec2Fixed::ZERO);
        world.units.mark_for_removal(dead);
        world.step();
        let heir = world.units.spawn(Vec2Fixed::ZERO);
        assert_eq!(heir.index, dead.index);

        // Ячейки с номером 99 никогда не было.
        let never_existed = UnitId {
            index: 99,
            generation: 0,
        };
        world.schedule_command(world.tick, move_to(never_existed, 1, 1));
        // Приказ погибшему не должен достаться наследнику его ячейки.
        world.schedule_command(world.tick, move_to(dead, 2, 2));

        world.step();

        assert!(world.commands.is_empty());
        let bystander = world.units.get(bystander).expect("юнит никто не удалял");
        assert_eq!(bystander.destination(), None);
        let heir = world.units.get(heir).expect("юнит никто не удалял");
        assert_eq!(heir.destination(), None);
    }

    #[test]
    fn command_for_a_marked_unit_does_not_break_the_step() {
        let mut world = World::new(0, Map::new(8, 8));
        let id = world.units.spawn(Vec2Fixed::ZERO);
        world.units.mark_for_removal(id);
        world.schedule_command(Tick::ZERO, move_to(id, 1, 1));

        world.step();

        // Команда применилась (до конца тика юнит жив), потом юнит удалён.
        assert_eq!(world.units.get(id), None);
        assert!(world.commands.is_empty());
    }

    #[test]
    #[should_panic(expected = "command for a tick that has already passed")]
    fn scheduling_a_command_for_a_past_tick_panics() {
        let mut world = World::new(0, Map::new(8, 8));
        world.step();
        world.step();
        world.schedule_command(Tick::from_raw(1), move_to(some_id(), 1, 1));
    }

    /// Хеш мира с одной командой в очереди на тик 10. Мир везде один
    /// и тот же, поэтому хеши различаются только командой.
    fn hash_with(command: Command) -> crate::hash::WorldHash {
        let mut world = World::new(0, Map::new(8, 8));
        world.schedule_command(Tick::from_raw(10), command);
        world.hash()
    }

    fn id(index: u32) -> UnitId {
        UnitId {
            index,
            generation: 0,
        }
    }

    fn group(units: Vec<UnitId>, x: i32, y: i32) -> Command {
        Command::MoveGroup {
            units,
            target: Vec2Fixed::from_ints(x, y),
        }
    }

    #[test]
    fn group_command_hash_depends_on_target_members_and_their_order() {
        let base = hash_with(group(vec![id(0), id(1)], 5, 5));

        assert_eq!(base, hash_with(group(vec![id(0), id(1)], 5, 5)));
        assert_ne!(base, hash_with(group(vec![id(0), id(1)], 5, 6)));
        assert_ne!(base, hash_with(group(vec![id(0), id(2)], 5, 5)));
        assert_ne!(base, hash_with(group(vec![id(0)], 5, 5)));
        // Порядок списка на результат приказа не влияет, но это разные
        // записи в очереди и в реплее.
        assert_ne!(base, hash_with(group(vec![id(1), id(0)], 5, 5)));
    }

    #[test]
    fn attack_commands_hash_depends_on_everything_inside() {
        let unit = |index, generation| UnitId { index, generation };
        let attack = |units: &[UnitId], target| {
            hash_with(Command::Attack {
                units: units.to_vec(),
                target,
            })
        };
        let attack_move = |units: &[UnitId], x, y| {
            hash_with(Command::AttackMove {
                units: units.to_vec(),
                target: Vec2Fixed::from_ints(x, y),
            })
        };
        let pair = [unit(0, 0), unit(1, 0)];
        let hashes = [
            attack(&pair, unit(2, 0)),
            attack(&pair, unit(3, 0)),
            attack(&pair, unit(2, 1)),
            attack(&pair[..1], unit(2, 0)),
            attack_move(&pair, 5, 6),
            attack_move(&pair, 6, 6),
            attack_move(&pair, 5, 5),
            attack_move(&pair[..1], 5, 6),
            hash_with(Command::MoveGroup {
                units: pair.to_vec(),
                target: Vec2Fixed::from_ints(5, 6),
            }),
        ];
        for first in 0..hashes.len() {
            for second in (first + 1)..hashes.len() {
                assert_ne!(hashes[first], hashes[second], "{first} и {second}");
            }
        }
    }

    #[test]
    fn group_of_one_and_plain_move_have_different_hashes() {
        assert_ne!(
            hash_with(group(vec![id(0)], 5, 5)),
            hash_with(move_to(id(0), 5, 5))
        );
    }

    #[test]
    fn empty_group_command_is_applied_without_effect() {
        let mut world = World::new(0, Map::new(8, 8));
        let unit = world.units.spawn(Vec2Fixed::from_ints(3, 3));
        world.schedule_command(world.tick, group(Vec::new(), 5, 5));

        world.step();

        assert!(world.commands.is_empty());
        assert!(world.path_queue.is_empty());
        let unit = world.units.get(unit).expect("юнит никто не удалял");
        assert_eq!(unit.position, Vec2Fixed::from_ints(3, 3));
    }

    #[test]
    fn group_order_into_a_wall_searches_from_the_nearest_free_place() {
        let mut map = Map::new(32, 32);
        // Клетка (15, 15) это x и y от 30 до 32.
        map.set_passable(CellCoord { x: 15, y: 15 }, false);
        let mut world = World::new(0, map);
        let first = world.units.spawn(Vec2Fixed::from_ints(3, 3));
        let second = world.units.spawn(Vec2Fixed::from_ints(6, 3));
        world.schedule_command(world.tick, group(vec![first, second], 31, 31));
        apply_commands(&mut world);

        assert_eq!(world.path_queue.len(), 1);
        let Waiting::Group(request) = &world.path_queue.requests()[0] else {
            panic!("ждали групповой запрос");
        };
        let nearest = formation_points(&world.map, Vec2Fixed::from_ints(31, 31), 2)[0];
        assert_ne!(nearest, Vec2Fixed::from_ints(31, 31));
        assert_eq!(request.target, nearest);

        world.step();
        for id in [first, second] {
            let unit = world.units.get(id).expect("юнит никто не удалял");
            assert!(unit.destination().is_some());
        }
    }

    #[test]
    fn group_order_outside_the_map_gives_every_unit_its_own_request() {
        let mut world = World::new(0, Map::new(8, 8));
        let first = world.units.spawn(Vec2Fixed::from_ints(3, 3));
        let second = world.units.spawn(Vec2Fixed::from_ints(6, 3));
        world.schedule_command(world.tick, group(vec![first, second], 100, 100));
        apply_commands(&mut world);

        assert_eq!(world.path_queue.len(), 2);
        assert_eq!(world.path_queue.waiting_units(), vec![first, second]);
    }
}
