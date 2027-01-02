//! Юнит и его идентификатор.
//!
//! На юнит нельзя ссылаться обычной ссылкой Rust: юниты лежат в общем
//! хранилище, появляются и гибнут, а помнить друг о друге должны дольше
//! одного тика (цель атаки, выделение игрока, команда из реплея). Поэтому
//! везде хранится `UnitId`, а сам юнит по нему достаётся из `UnitStore`.
//!
//! В идентификаторе два числа. `index` это номер ячейки хранилища.
//! Ячейка погибшего юнита потом достаётся новому, поэтому одного номера
//! мало: старая ссылка «моя цель в ячейке 5» указала бы на чужой юнит.
//! `generation` (поколение) это счётчик того, сколько раз ячейку
//! освобождали. У нового жильца поколение другое, и старый идентификатор
//! перестаёт подходить.

use crate::blocked_stop::Progress;
use crate::fixed::Fixed;
use crate::hash::StateHasher;
use crate::modules::Modules;
use crate::stance::Stance;
use crate::vec2::Vec2Fixed;

/// Радиус, с которым создаётся любой юнит: 1 единица мира, как у куба
/// 2 на 2, которым юнит рисуется в клиенте. Пока один на всех: в файле
/// параметров его нет, потому что на одинаковый радиус рассчитаны строй,
/// проходы у стен и возврат на пост.
pub const UNIT_RADIUS: Fixed = Fixed::ONE;

/// Вид юнита. От него зависят разгон и поворот (`unit_stats.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitKind {
    /// Пехота: поворачивает и набирает скорость мгновенно.
    Infantry,
    /// Техника: разгоняется постепенно, поворачивает с ограниченной
    /// скоростью, при большом угле разворачивается на месте.
    Vehicle,
    /// Артиллерия: самоходная гаубица. Едет как техника, но башни у неё нет:
    /// целится корпусом и стреляет только стоя.
    Artillery,
}

/// Чей юнит. Враг это юнит другой стороны.
///
/// Игрок и сторона пока одно и то же: бой идёт один на один. Союзников,
/// которым понадобился бы отдельный номер игрока, в версии 1.0 нет.
///
/// Перечисление, а не число: сторон ровно две, и третьей по ошибке
/// взяться неоткуда. Кто из них человек, а кто ИИ, симуляция не знает.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    First,
    Second,
}

impl Side {
    /// Записывает сторону в хеш. Номер стороны часть формата хеша.
    pub fn hash_into(self, hasher: &mut StateHasher) {
        match self {
            Side::First => hasher.write_u8(0),
            Side::Second => hasher.write_u8(1),
        }
    }
}

/// Что юнит делает.
///
/// Всё, что нужно только в одном состоянии, лежит внутри него: «едет
/// по приказу, но с постом» записать нельзя.
///
/// Пост это точка, где юнит должен стоять: где он появился или куда
/// приехал. Сбитый с поста возвращается (`post_return.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitState {
    /// Стоит. Пути нет.
    Standing { post: Vec2Fixed },
    /// Едет по приказу. Путь пуст, только пока его ищет очередь запросов
    /// (`path_queue.rs`). Юнит с башней при этом стреляет
    /// (`Unit::passing_target`).
    Moving,
    /// Едет обратно на пост, с которого его столкнули. Путь пуст, только
    /// пока очередь ищет обход.
    Returning { post: Vec2Fixed },
    /// Приехал по приказу и переходит в укрытие рядом (`take_cover.rs`).
    /// Место в укрытии это уже его пост. На врага по дороге не отвлекается,
    /// этим состояние и отличается от `Returning`.
    TakingCover { post: Vec2Fixed },
    /// Едет по приказу «иди с атакой»: как `Moving`, но встанет, когда
    /// враг окажется на дальности оружия (`attack.rs`).
    AttackMoving,
    /// Атакует юнита `target`. Путь пуст: стоит и целится. Не пуст:
    /// едет к ней.
    Attacking {
        target: UnitId,
        reason: AttackReason,
    },
}

/// Почему юнит атакует. От этого зависит, вправе ли он сменить цель, едет
/// ли за ней и что делает потом.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AttackReason {
    /// Приказано атаковать именно эту цель: юнит едет за ней и цели
    /// не меняет.
    Ordered,
    /// Встретил врага, когда шёл с атакой: стоит, а потом поедет дальше,
    /// к `goal`.
    OnTheMove { goal: Vec2Fixed },
    /// Стоял без приказа и заметил врага. Может подъехать к нему, но
    /// недалеко от своего места (`pursuit.rs`), а потом возвращается.
    /// Его место по-прежнему в `post`.
    OnGuard { post: Vec2Fixed },
}

/// Идентификатор юнита. Поля открыты: подделанный идентификатор безвреден
/// (хранилище просто никого по нему не найдёт), а хешу мира и реплею
/// нужны оба числа.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UnitId {
    /// Номер ячейки в хранилище.
    pub index: u32,
    /// Сколько раз эту ячейку освобождали до появления этого юнита.
    pub generation: u32,
}

/// Юнит. Пока у него есть вид, место на карте, курс, скорость, радиус,
/// путь, сторона и здоровье; по пути его ведёт система `move_units` из `movement.rs`, соседей на пути он
/// объезжает по правилам `avoidance.rs`, а друг из друга юнитов
/// выталкивает `resolve_collisions` из `collision.rs`.
///
/// `Copy` у юнита нет: внутри лежит список, а список копируется только
/// явно, через `clone()`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Unit {
    /// Собственный идентификатор. Повторяет номер ячейки, в которой юнит
    /// лежит, зато при обходе всех юнитов не нужно передавать его отдельно.
    pub id: UnitId,
    pub kind: UnitKind,
    pub position: Vec2Fixed,
    /// Курс: куда юнит смотрит. Вектор длины 1 (с точностью
    /// до округления). Стоящий юнит хранит курс, с которым остановился;
    /// у нового юнита курс (1, 0).
    pub heading: Vec2Fixed,
    /// Куда смотрит ствол: вектор длины 1 в осях мира. У вида без башни
    /// равен `heading`. Ведёт его `turret.rs`.
    pub aim: Vec2Fixed,
    /// В кого юнит с башней стреляет по дороге, не сворачивая с неё. Бывает
    /// только у едущего по обычному приказу (`UnitState::Moving`), выбирает
    /// его `attack.rs`.
    ///
    /// Лежит здесь, а не внутри состояния: приказ и обмен местами в группе
    /// заново записывают состояние, а цель при этом должна остаться.
    pub passing_target: Option<UnitId>,
    /// К кому стоящий танк поворачивается лбом (`threat.rs`). `None`
    /// у едущего и у того, кому никто не опасен. Это не обязательно его
    /// цель: башня может бить другого.
    pub threat: Option<UnitId>,
    /// Куда юниту велено смотреть, когда он стоит (`facing.rs`): вектор
    /// длины 1. `None`: не велено, стоит как встал. У едущего курс ждёт
    /// приезда, новый приказ ехать или атаковать его стирает.
    pub facing: Option<Vec2Fixed>,
    /// Сколько единиц мира юнит проезжает за тик сейчас. От нуля
    /// до `max_speed` своего вида; у стоящего ноль.
    pub speed: Fixed,
    /// Юнит для столкновений это круг с центром в `position` и таким
    /// радиусом. Всегда больше нуля. Для карты юнит по-прежнему точка:
    /// путь ищется без учёта радиуса.
    pub radius: Fixed,
    /// Точки, которые юниту осталось пройти, по порядку: сначала
    /// ближайшая, последней стоит цель приказа. Пустой список: приказа
    /// нет, юнит стоит. Приказ (`Command::MoveTo` или `MoveGroup`) ставит
    /// запрос пути в очередь (`path_queue.rs`), она и записывает сюда
    /// найденный путь;
    /// пока запрос ждёт, список пуст. Пройденная точка убирается из начала.
    pub path: Vec<Vec2Fixed>,
    /// Номер последнего группового приказа, по которому юнит едет или
    /// приехал. `None`: приказа не было, он был личный (`MoveTo`) или
    /// группа из одного юнита. Соседи с одним номером меняются местами
    /// (`place_swap.rs`).
    pub group_order: Option<u32>,
    /// Что юнит делает. Путь (`path`) говорит, как он при этом едет.
    pub state: UnitState,
    /// Как давно юнит не продвигается: см. `blocked_stop.rs`.
    pub progress: Progress,
    /// Чей это юнит. Не меняется, пока юнит жив.
    pub side: Side,
    /// Сколько здоровья осталось: от 1 до `UnitStats::max_health` своего
    /// вида. Отнимает его только `damage.rs`. Ноль бывает лишь
    /// у погибшего, до конца того же тика.
    pub health: u32,
    /// Через сколько тиков оружие выстрелит снова. Ноль: заряжено. Не больше
    /// перезарядки своего оружия, у безоружного всегда ноль (`firing.rs`).
    pub reload_left: u32,
    /// Как юнит ведёт себя без приказа (`stance.rs`).
    pub stance: Stance,
    /// Какие модули выбиты и сколько их ещё чинить (`modules.rs`).
    pub modules: Modules,
}

impl Unit {
    /// Может ли юнит ехать и поворачивать корпус: цела ли гусеница.
    pub fn can_drive(&self) -> bool {
        self.modules.tracks == 0
    }

    /// Цело ли орудие. У безоружного тоже «да»: есть ли оружие, говорят
    /// параметры вида.
    pub fn is_gun_working(&self) -> bool {
        self.modules.gun == 0
    }

    /// Куда юнит идёт в итоге: последняя точка пути. `None`: юнит стоит.
    pub fn destination(&self) -> Option<Vec2Fixed> {
        // `last` даёт ссылку на последний элемент, `copied` делает
        // из неё само значение.
        self.path.last().copied()
    }

    /// Отправляет юнита по приказу вдоль `path`. Прежний пост забыт:
    /// теперь место юнита в конце этого пути.
    ///
    /// Цель остаётся: уходящий из боя отстреливается, и башня не дёргается
    /// от каждого нового приказа. Вправе ли юнит стрелять на ходу, здесь
    /// неизвестно: лишнюю цель в этом же тике уберёт `attack.rs`.
    pub fn drive_along(&mut self, path: Vec<Vec2Fixed>) {
        match self.state {
            UnitState::Attacking { target, .. } => self.passing_target = Some(target),
            UnitState::Standing { .. }
            | UnitState::Moving
            | UnitState::Returning { .. }
            | UnitState::TakingCover { .. }
            | UnitState::AttackMoving => {}
        }
        self.path = path;
        self.state = UnitState::Moving;
        self.progress = Progress::starting_at(self.position);
    }

    /// Юнит бросает всё и встаёт там, где он есть: теперь его пост здесь.
    pub fn stand_here(&mut self) {
        self.path.clear();
        self.passing_target = None;
        self.speed = Fixed::ZERO;
        self.state = UnitState::Standing {
            post: self.position,
        };
        self.progress = Progress::starting_at(self.position);
    }

    /// Записывает юнит в хеш мира.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        // Структуры разбираются на поля целиком. Если в `Unit`, `UnitId`
        // или `Vec2Fixed` появится новое поле, эти строки перестанут
        // компилироваться и напомнят добавить его в хеш.
        let Unit {
            id,
            kind,
            position,
            heading,
            aim,
            passing_target,
            threat,
            facing,
            speed,
            radius,
            path,
            group_order,
            state,
            progress,
            side,
            health,
            reload_left,
            stance,
            modules,
        } = self;
        let UnitId { index, generation } = *id;
        let Vec2Fixed { x, y } = *position;

        hasher.write_u32(index);
        hasher.write_u32(generation);
        // Номер вида. Он часть формата хеша: у нового вида будет свой
        // номер, старые не меняются.
        match kind {
            UnitKind::Infantry => hasher.write_u8(0),
            UnitKind::Vehicle => hasher.write_u8(1),
            UnitKind::Artillery => hasher.write_u8(2),
        }
        hasher.write_i64(x.raw());
        hasher.write_i64(y.raw());
        let Vec2Fixed {
            x: heading_x,
            y: heading_y,
        } = *heading;
        hasher.write_i64(heading_x.raw());
        hasher.write_i64(heading_y.raw());
        let Vec2Fixed { x: aim_x, y: aim_y } = *aim;
        hasher.write_i64(aim_x.raw());
        hasher.write_i64(aim_y.raw());
        // Сначала «есть ли цель», как у номера приказа ниже.
        match passing_target {
            None => hasher.write_u8(0),
            Some(UnitId { index, generation }) => {
                hasher.write_u8(1);
                hasher.write_u32(*index);
                hasher.write_u32(*generation);
            }
        }
        // Так же, как цель по дороге.
        match threat {
            None => hasher.write_u8(0),
            Some(UnitId { index, generation }) => {
                hasher.write_u8(1);
                hasher.write_u32(*index);
                hasher.write_u32(*generation);
            }
        }
        match facing {
            None => hasher.write_u8(0),
            Some(Vec2Fixed { x, y }) => {
                hasher.write_u8(1);
                hasher.write_i64(x.raw());
                hasher.write_i64(y.raw());
            }
        }
        hasher.write_i64(speed.raw());
        hasher.write_i64(radius.raw());
        // Сначала число точек пути, потом сами точки: иначе путь
        // из одной точки (0, 0) нельзя было бы отличить от пустого.
        let point_count = match u64::try_from(path.len()) {
            Ok(count) => count,
            Err(_) => panic!("Unit: path length does not fit in u64"),
        };
        hasher.write_u64(point_count);
        for point in path {
            let Vec2Fixed { x, y } = *point;
            hasher.write_i64(x.raw());
            hasher.write_i64(y.raw());
        }
        // Сначала «есть ли номер», потом сам номер: иначе приказ 0 нельзя
        // было бы отличить от «приказа нет».
        match group_order {
            None => hasher.write_u8(0),
            Some(number) => {
                hasher.write_u8(1);
                hasher.write_u32(*number);
            }
        }
        // Номера состояний часть формата хеша, как номера видов.
        match state {
            UnitState::Standing {
                post: Vec2Fixed { x, y },
            } => {
                hasher.write_u8(0);
                hasher.write_i64(x.raw());
                hasher.write_i64(y.raw());
            }
            UnitState::Moving => hasher.write_u8(1),
            UnitState::Returning {
                post: Vec2Fixed { x, y },
            } => {
                hasher.write_u8(2);
                hasher.write_i64(x.raw());
                hasher.write_i64(y.raw());
            }
            UnitState::AttackMoving => hasher.write_u8(3),
            UnitState::Attacking {
                target: UnitId { index, generation },
                reason,
            } => {
                hasher.write_u8(4);
                hasher.write_u32(*index);
                hasher.write_u32(*generation);
                match reason {
                    AttackReason::Ordered => hasher.write_u8(0),
                    AttackReason::OnTheMove {
                        goal: Vec2Fixed { x, y },
                    } => {
                        hasher.write_u8(1);
                        hasher.write_i64(x.raw());
                        hasher.write_i64(y.raw());
                    }
                    AttackReason::OnGuard {
                        post: Vec2Fixed { x, y },
                    } => {
                        hasher.write_u8(2);
                        hasher.write_i64(x.raw());
                        hasher.write_i64(y.raw());
                    }
                }
            }
            UnitState::TakingCover {
                post: Vec2Fixed { x, y },
            } => {
                hasher.write_u8(5);
                hasher.write_i64(x.raw());
                hasher.write_i64(y.raw());
            }
        }
        let Progress {
            from: Vec2Fixed { x, y },
            ticks,
        } = *progress;
        hasher.write_i64(x.raw());
        hasher.write_i64(y.raw());
        hasher.write_u32(ticks);
        side.hash_into(hasher);
        hasher.write_u32(*health);
        hasher.write_u32(*reload_left);
        stance.hash_into(hasher);
        modules.hash_into(hasher);
    }
}
