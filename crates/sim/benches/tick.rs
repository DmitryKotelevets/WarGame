//! Замер времени тика на 300 юнитах (шаг 6.7).
//!
//! Запуск: `cargo bench -p sim`. Один случай: `cargo bench -p sim -- crowd`.
//!
//! Это не тест: файл ничего не проверяет на «прошло или упало», он
//! печатает время. В `scripts/check.sh` и CI он не входит: время на чужих
//! серверах шумит. Запускается руками, когда меняется код симуляции,
//! от которого зависит скорость. Собирается с полной оптимизацией,
//! поэтому самопроверка мира (`check_invariants`) в замер не попадает,
//! как и в игре у игрока.
//!
//! Случаи. Во всех 300 юнитов: 150 пехотинцев и 150 единиц техники.
//!
//! - `standing`: все стоят. Цена пустого тика: две сетки соседей
//!   и проверка столкновений.
//! - `order_search`: групповой приказ через карту со стенами; тики, пока
//!   очередь запросов пути не опустеет. Здесь работает поиск пути.
//! - `order_march`: тот же приказ, следующие тики: движение, избегание,
//!   столкновения, проходы в стене.
//! - `streams`: два отряда по 150 едут навстречу друг другу по ровной
//!   карте. Худший случай для избегания.
//! - `crowd`: 300 юнитов созданы командами в одной точке. Худший случай
//!   для сетки соседей и расталкивания.
//! - `enemy_press`: 150 юнитов упёрлись в 150 стоящих врагов, давят
//!   и через три секунды начинают останавливаться.
//!   Худший случай для правил `enemy_hold.rs`.
//!
//! - `attack_move`: 300 юнитов двух сторон идут с атакой навстречу друг
//!   другу, встают на дальности и стреляют. Часть гибнет, и к концу прогона
//!   тик дешевле; сколько осталось, печатается.
//!
//! Замер делает крейт `criterion`: запускает код много раз и считает
//! статистику. Случаи, кроме первого, меняют мир, поэтому мир строится
//! заново перед каждым прогоном, и постройка во время не входит.
//! Criterion печатает время всего прогона и число тиков в секунду
//! (`thrpt`); время одного тика это единица, делённая на это число.
//!
//! Criterion даёт среднее, а кадр срывает самый тяжёлый тик. Поэтому
//! перед каждым случаем один прогон меряется вручную, тик за тиком,
//! и печатается строка `profile`: средний и самый долгий тик. Это один
//! прогон без статистики: число грубое, но порядок величины показывает.

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use sim::command::Command;
use sim::map::Map;
use sim::map_text::parse_map;
use sim::tick::Tick;
use sim::unit::{Side, UnitId, UnitKind, UnitState};
use sim::vec2::Vec2Fixed;
use sim::world::World;
use std::time::{Duration, Instant};

/// Сколько юнитов в каждом случае: цель вехи 6.
const UNIT_COUNT: usize = 300;

/// Карта клиента: 64 на 64 клетки, стены и холмы. `include_str!`
/// вставляет текст файла в программу при сборке: читать файл при
/// запуске не нужно.
const FIELD_MAP: &str = include_str!("../../../maps/field_big.txt");

/// Расстояние между соседями в стартовом блоке, в метрах. При радиусе
/// юнита 1 м между соседями остаётся метр: никто никого не толкает.
const BLOCK_STEP: i32 = 3;

/// Сколько тиков меряются случаи с движением: 10 секунд игры.
const MARCH_TICKS: u32 = 300;

/// Сколько тиков меряется случай со встречными потоками: 20 секунд.
const STREAMS_TICKS: u32 = 600;

/// Сид мира. В этих прогонах случайность не используется.
const SEED: u64 = 67;

fn field_map() -> Map {
    parse_map(FIELD_MAP).expect("maps/field_big.txt must be a valid map")
}

/// Ровная карта того же размера, что карта клиента.
fn flat_map() -> Map {
    Map::new(64, 64)
}

/// Ставит блок юнитов: `columns` на `rows`, левый нижний в точке
/// (`corner_x`, `corner_y`). Виды чередуются: пехота, техника.
fn spawn_block(
    world: &mut World,
    corner_x: i32,
    corner_y: i32,
    columns: i32,
    rows: i32,
) -> Vec<UnitId> {
    let mut ids = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let position =
                Vec2Fixed::from_ints(corner_x + column * BLOCK_STEP, corner_y + row * BLOCK_STEP);
            let cell = world
                .map
                .cell_at(position)
                .expect("the block must be inside the map");
            assert!(
                world.map.is_passable(cell),
                "the block must not stand in a wall: {position:?}"
            );
            let kind = if ids.len() % 2 == 0 {
                UnitKind::Infantry
            } else {
                UnitKind::Vehicle
            };
            ids.push(world.units.spawn_kind(position, kind));
        }
    }
    ids
}

/// 300 юнитов стоят блоком 30 на 10 на юге карты клиента, южнее длинной
/// стены.
fn standing_world() -> (World, Vec<UnitId>) {
    let mut world = World::new(SEED, field_map());
    let ids = spawn_block(&mut world, 10, 4, 30, 10);
    assert_eq!(ids.len(), UNIT_COUNT);
    (world, ids)
}

/// Те же 300 юнитов с групповым приказом на тик 0: на площадку севернее
/// длинной стены. Дорога идёт через два прохода в стене.
fn order_world() -> World {
    let (mut world, ids) = standing_world();
    world.schedule_command(
        Tick::ZERO,
        Command::MoveGroup {
            units: ids,
            target: Vec2Fixed::from_ints(64, 70),
        },
    );
    world
}

/// Шагает, пока очередь запросов пути не опустеет. Отвечает, сколько
/// тиков это заняло: столько ждёт пути последний юнит группы.
fn run_search(world: &mut World) -> u32 {
    // Первый шаг применяет приказ: до него очередь пуста.
    world.step();
    let mut ticks = 1;
    while !world.path_queue.is_empty() {
        world.step();
        ticks += 1;
        assert!(ticks < 100_000, "the path queue never became empty");
    }
    ticks
}

/// Мир после того, как все юниты группы получили пути: старт марша.
fn march_world() -> World {
    let mut world = order_world();
    run_search(&mut world);
    world
}

/// Два отряда по 150 на ровной карте, каждый получил приказ ехать туда,
/// где стоит другой.
fn streams_world() -> World {
    let mut world = World::new(SEED, flat_map());
    let west = spawn_block(&mut world, 20, 40, 10, 15);
    let east = spawn_block(&mut world, 80, 40, 10, 15);
    assert_eq!(west.len() + east.len(), UNIT_COUNT);
    // Центры блоков: блок 10 на 15 с шагом 3 занимает 27 на 42 метра.
    world.schedule_command(
        Tick::ZERO,
        Command::MoveGroup {
            units: west,
            target: Vec2Fixed::from_ints(93, 61),
        },
    );
    world.schedule_command(
        Tick::ZERO,
        Command::MoveGroup {
            units: east,
            target: Vec2Fixed::from_ints(33, 61),
        },
    );
    world
}

/// Пустая ровная карта и 300 команд создания в одной точке на тик 0,
/// как `spawn` из консоли клиента.
fn crowd_world() -> World {
    let mut world = World::new(SEED, flat_map());
    for number in 0..UNIT_COUNT {
        let kind = if number % 2 == 0 {
            UnitKind::Infantry
        } else {
            UnitKind::Vehicle
        };
        world.schedule_command(
            Tick::ZERO,
            Command::SpawnUnit {
                kind,
                side: Side::First,
                position: Vec2Fixed::from_ints(64, 64),
            },
        );
    }
    world
}

/// 150 врагов стоят шестью плотными рядами по 25, 150 юнитов едут сквозь
/// них на другую сторону карты и упираются.
fn enemy_press_world() -> World {
    let mut world = World::new(SEED, flat_map());
    let west = spawn_block(&mut world, 20, 40, 10, 15);
    for row in 0..6 {
        for column in 0..25 {
            // Через 2 м: корпуса вплотную, щелей нет.
            let position = Vec2Fixed::from_ints(64 + row * 2, 37 + column * 2);
            world.create_unit(position, UnitKind::Infantry, Side::Second);
        }
    }
    assert_eq!(world.units.len(), UNIT_COUNT);
    world.schedule_command(
        Tick::ZERO,
        Command::MoveGroup {
            units: west,
            target: Vec2Fixed::from_ints(105, 61),
        },
    );
    world
}

/// Два отряда по 150 разных сторон идут с атакой туда, где стоит другой.
fn attack_move_world() -> World {
    let mut world = World::new(SEED, flat_map());
    let west = spawn_block(&mut world, 20, 40, 10, 15);
    let east = spawn_block(&mut world, 80, 40, 10, 15);
    assert_eq!(west.len() + east.len(), UNIT_COUNT);
    for id in &east {
        let unit = world.units.get_mut(*id).expect("the unit was just created");
        unit.side = Side::Second;
    }
    for (units, x) in [(west, 93), (east, 33)] {
        world.schedule_command(
            Tick::ZERO,
            Command::AttackMove {
                units,
                target: Vec2Fixed::from_ints(x, 61),
            },
        );
    }
    world
}

/// Делает `ticks` шагов.
fn run_ticks(world: &mut World, ticks: u32) {
    for _ in 0..ticks {
        world.step();
    }
}

/// Сумма координат всех юнитов: одно число, по которому видно, сдвинулся
/// ли кто-нибудь. Нужна только проверкам «мир тот, что задуман».
fn position_sum(world: &World) -> Vec2Fixed {
    let mut sum = Vec2Fixed::from_ints(0, 0);
    for unit in world.units.iter() {
        sum = sum + unit.position;
    }
    sum
}

/// Один прогон, измеренный вручную тик за тиком: печатает средний
/// и самый долгий тик. Возвращает мир после прогона.
fn print_profile(name: &str, mut world: World, ticks: u32) -> World {
    let mut total = Duration::ZERO;
    let mut worst = Duration::ZERO;
    let mut worst_tick = 0;
    for tick in 0..ticks {
        let start = Instant::now();
        world.step();
        let spent = start.elapsed();
        total += spent;
        if spent > worst {
            worst = spent;
            worst_tick = tick;
        }
    }
    let mean = total / ticks;
    println!(
        "profile {name}: {ticks} ticks, mean {:.1} us, worst {:.1} us (tick {worst_tick})",
        mean.as_secs_f64() * 1_000_000.0,
        worst.as_secs_f64() * 1_000_000.0,
    );
    world
}

fn bench_standing(criterion: &mut Criterion) {
    let (world, _) = standing_world();
    let before = position_sum(&world);
    let mut world = print_profile("standing", world, MARCH_TICKS);
    assert_eq!(world.units.len(), UNIT_COUNT);
    assert_eq!(position_sum(&world), before, "standing units must not move");

    // Мир от тика к тику не меняется (растёт только счётчик), поэтому
    // один мир шагает много раз подряд.
    let mut group = criterion.benchmark_group("tick_300");
    group.throughput(Throughput::Elements(1));
    group.bench_function("standing", |bencher| bencher.iter(|| world.step()));
    group.finish();
}

fn bench_order_search(criterion: &mut Criterion) {
    // Число тиков поиска одно и то же в каждом прогоне: симуляция
    // детерминирована.
    let mut world = order_world();
    let search_ticks = run_search(&mut world);
    assert_eq!(world.units.len(), UNIT_COUNT);
    assert!(world.path_queue.is_empty());
    println!(
        "order: all {UNIT_COUNT} units have a path after {search_ticks} ticks ({:.2} s of game time)",
        f64::from(search_ticks) / f64::from(sim::TICKS_PER_SECOND),
    );
    print_profile("order_search", order_world(), search_ticks);

    let mut group = criterion.benchmark_group("tick_300");
    group.throughput(Throughput::Elements(u64::from(search_ticks)));
    group.bench_function("order_search", |bencher| {
        bencher.iter_batched(
            order_world,
            |mut world| {
                run_ticks(&mut world, search_ticks);
                // Мир возвращается наружу: criterion удалит его после
                // остановки часов, и удаление во время не войдёт.
                world
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

fn bench_order_march(criterion: &mut Criterion) {
    let start = march_world();
    let before = position_sum(&start);
    let after = print_profile("order_march", start, MARCH_TICKS);
    assert_eq!(after.units.len(), UNIT_COUNT);
    assert_ne!(position_sum(&after), before, "the group must be moving");

    let mut group = criterion.benchmark_group("tick_300");
    group.throughput(Throughput::Elements(u64::from(MARCH_TICKS)));
    // Прогон долгий (постройка мира с поиском путей плюс марш), поэтому
    // проб меньше обычных ста.
    group.sample_size(20);
    group.bench_function("order_march", |bencher| {
        bencher.iter_batched(
            march_world,
            |mut world| {
                run_ticks(&mut world, MARCH_TICKS);
                world
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

fn bench_streams(criterion: &mut Criterion) {
    let start = streams_world();
    let before = position_sum(&start);
    assert_eq!(start.units.len(), UNIT_COUNT);
    let after = print_profile("streams", start, STREAMS_TICKS);
    // Сумма координат у встречных потоков могла бы и сойтись, но только
    // если оба отряда сдвинулись ровно одинаково; техника и пехота
    // разгоняются по-разному, а блоки не зеркальны по составу.
    assert_ne!(position_sum(&after), before, "the streams must be moving");

    let mut group = criterion.benchmark_group("tick_300");
    group.throughput(Throughput::Elements(u64::from(STREAMS_TICKS)));
    group.sample_size(20);
    group.bench_function("streams", |bencher| {
        bencher.iter_batched(
            streams_world,
            |mut world| {
                run_ticks(&mut world, STREAMS_TICKS);
                world
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

/// Сколько пар юнитов пересекается: расстояние между центрами меньше
/// суммы радиусов. Перебор всех пар; нужен один раз, для справки.
fn overlapping_pairs(world: &World) -> usize {
    let units: Vec<&sim::unit::Unit> = world.units.iter().collect();
    let mut pairs = 0;
    for first in 0..units.len() {
        for second in (first + 1)..units.len() {
            let gap = (units[first].position - units[second].position).length();
            if gap < units[first].radius + units[second].radius {
                pairs += 1;
            }
        }
    }
    pairs
}

fn bench_crowd(criterion: &mut Criterion) {
    let after = print_profile("crowd", crowd_world(), MARCH_TICKS);
    assert_eq!(after.units.len(), UNIT_COUNT);
    // Справка, а не замер: успела ли куча разойтись за время прогона.
    println!(
        "crowd: {} overlapping pairs after {MARCH_TICKS} ticks",
        overlapping_pairs(&after)
    );

    let mut group = criterion.benchmark_group("tick_300");
    group.throughput(Throughput::Elements(u64::from(MARCH_TICKS)));
    group.sample_size(20);
    group.bench_function("crowd", |bencher| {
        bencher.iter_batched(
            crowd_world,
            |mut world| {
                run_ticks(&mut world, MARCH_TICKS);
                world
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

fn bench_enemy_press(criterion: &mut Criterion) {
    let after = print_profile("enemy_press", enemy_press_world(), STREAMS_TICKS);
    // Справка, а не замер: сколько пар налезло друг на друга в давке.
    println!(
        "enemy_press: {} overlapping pairs after {STREAMS_TICKS} ticks",
        overlapping_pairs(&after)
    );

    let mut group = criterion.benchmark_group("tick_300");
    group.throughput(Throughput::Elements(u64::from(STREAMS_TICKS)));
    group.sample_size(20);
    group.bench_function("enemy_press", |bencher| {
        bencher.iter_batched(
            enemy_press_world,
            |mut world| {
                run_ticks(&mut world, STREAMS_TICKS);
                world
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

fn bench_attack_move(criterion: &mut Criterion) {
    let after = print_profile("attack_move", attack_move_world(), STREAMS_TICKS);
    // Справка, а не замер: все ли заняли позиции.
    let mut attacking = 0;
    for unit in after.units.iter() {
        if matches!(unit.state, UnitState::Attacking { .. }) {
            attacking += 1;
        }
    }
    println!(
        "attack_move: {attacking} of {} living units attack after {STREAMS_TICKS} ticks",
        after.units.len()
    );
    assert!(attacking > 0, "the two sides must have met");

    let mut group = criterion.benchmark_group("tick_300");
    group.throughput(Throughput::Elements(u64::from(STREAMS_TICKS)));
    group.sample_size(20);
    group.bench_function("attack_move", |bencher| {
        bencher.iter_batched(
            attack_move_world,
            |mut world| {
                run_ticks(&mut world, STREAMS_TICKS);
                world
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

// Макросы criterion: первый собирает функции замера в группу `benches`,
// второй пишет функцию `main`, которая эту группу запускает.
criterion_group!(
    benches,
    bench_standing,
    bench_order_search,
    bench_order_march,
    bench_streams,
    bench_crowd,
    bench_enemy_press,
    bench_attack_move
);
criterion_main!(benches);
