# Рендеринг в yuyib-render

## Аппаратные метки кадра

`Renderer` и `OffscreenRenderer` по умолчанию работают без запросов времени.
Для замера выберите `GpuTimingMode::Frame` или `FrameAndGraph` при создании
устройства. Первая метка ставится перед очисткой, последняя после команд
кадра и постобработки. Чтение меток, захват текстуры, ожидание
поверхности и показ изображения в интервал не входят.

```rust,no_run
use yuyib_render::{ClearColor, GpuTimingMode, GpuTimingStatus, OffscreenRenderer, RenderGraph};

fn draw(renderer: &mut OffscreenRenderer, graph: &mut RenderGraph) {
    match renderer.poll_gpu_timing() {
        Ok(Some(t)) => println!("Кадр {}  GPU {:?}", t.frame_serial, t.gpu_duration),
        Ok(None) => {}
        Err(error) => eprintln!("{error}"),
    }
    renderer.render_frame(ClearColor::default(), |frame| {
        if let Err(error) = graph.execute(frame) {
            eprintln!("{error}");
        }
    });
}

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut renderer = OffscreenRenderer::new_with_gpu_timings(
    1920, 1080, GpuTimingMode::FrameAndGraph,
)?;
let status = renderer.gpu_timing_stats().status;
if !matches!(status, GpuTimingStatus::Active { .. }) {
    eprintln!("Метки GPU недоступны {status:?}");
}

// Вызывайте draw на каждом шаге с графом приложения.
# draw(&mut renderer, &mut RenderGraph::new());
# Ok(())
# }
```

Для окна используйте `Renderer::new_with_gpu_timings(&window, mode)`.
Оба рендерера предоставляют `new_async_with_gpu_timings`. Устройство и очередь
общие для отрисовки и запросов. Пропущенный оконный кадр без отправки команд
не занимает слот.

## Как читать результаты

- `gpu_timing_stats().status` сообщает `Disabled`, `Active`,
  `Unavailable(reason)` или `Failed(error)`. Для меток всего кадра требуются
  `TIMESTAMP_QUERY` и `TIMESTAMP_QUERY_INSIDE_ENCODERS`. Программный адаптер,
  отсутствие функций или некорректный период исключают замер. Если драйвер
  отверг запрос дополнительных функций, рендерер один раз запрашивает
  обычное устройство на заново выбранном адаптере. Ошибка базового устройства
  возвращается вызывающему коду.
- `poll_gpu_timing()` за один вызов отдаёт до одного результата в порядке
  отправки. `Ok(None)` означает, что готового результата нет. Для сопоставления
  с `RenderFrame` используйте `device_id`, `frame_serial` и `size`.
- Сначала вычитаются целые тики. Их разность `elapsed_ticks` умножается
  на `period_ns` очереди. Нулевая длительность, обратный ход счётчика и
  переполнение дают `InvalidTimestamps` и увеличивают `invalid_frames`.
  Следующий результат остаётся доступен. Ошибка чтения буфера или опроса
  устройства переводит замеры в `Failed` до создания нового рендерера.
- `FrameAndGraph` хранит интервалы вокруг вызовов проходов
  `RenderGraph::execute`. Пара `graph_index` и `pass` различает одинаковые
  локальные ID во вложенных графах. Нумерация вызовов графа начинается с нуля
  в каждом кадре. Поле `succeeded` отражает результат записи команд.
  У отдельного прохода может быть ошибка `gpu_duration` при корректной
  длительности кадра.
- Вложенные интервалы перекрываются. Драйвер может переупорядочивать команды.
  Для общей длительности используйте метки кадра. `RenderPassTiming::cpu_duration`
  и `YUYIB_RENDER_GRAPH_TIMINGS` по-прежнему описывают работу CPU.

## Пределы и сброс

У каждого рендерера четыре слота. В слоте есть набор запросов, буфер
разрешения запросов и буфер чтения. Размеры ниже относятся к данным двух
буферов без внутренних выделений драйвера.

| Режим | Меток на слот | Данные четырёх слотов |
| --- | ---: | ---: |
| `Disabled` или `Unavailable` | 0 | 0 байт |
| `Frame` | 2 | 128 байт |
| `FrameAndGraph` | 34 | 2 176 байт |

Вызов `render_frame` отправляет команды и регистрирует `map_async`.
`poll_gpu_timing` использует только неблокирующий `PollType::Poll`.
Забирайте результаты регулярно. Даже готовый результат занимает слот до чтения.
При заполнении всех слотов кадр рисуется без замера, растёт `skipped_frames`.
После первых 16 проходов графа запись команд продолжается, число проходов
сверх бюджета видно в `omitted_passes`.

`reset_gpu_timings()` обнуляет счётчики и помечает старые результаты для
удаления. Опрос освобождает их слоты после завершения чтения. До этого они
входят в `pending_frames`. При смене размера применяется тот же сброс.
`OffscreenRenderer::resize` сохраняет устройство и нумерацию кадров.
Ошибочный размер и повтор текущего размера сохраняют прежние результаты.

## Процентили одной серии

`FrameTimePercentiles::from_samples(&mut times)` сортирует срез `Duration`
на месте. Для пустого среза возвращается `None`. В результате есть число
замеров `samples`, медиана `p50` и значения `p95` и `p99`. Половина наносекунды
при усреднении двух центральных значений округляется вниз. Ранги для p95
и p99 равны `ceil(0.95 * n)` и `ceil(0.99 * n)` с нумерацией от единицы.

Собирайте длительности после прогрева отдельно для каждого устройства,
размера, сцены и источника времени. Для GPU берите `GpuFrameTiming::gpu_duration`
только у кадров своей серии. Не заполняйте пропуски нулями. В примере
`render_reference_3d` перед оценкой бюджета проверяются все номера кадров
и размеры. Время CPU, аппаратные метки и чтение RGBA8 идут отдельными рядами.

## Проверка на Windows

```sh
cargo run --locked --release -p yuyib-render -j 1 --example gpu_timings -- --vulkan
cargo run --locked --release -p yuyib-render -j 1 --example gpu_timings -- --dx12
cargo test --locked -p yuyib-render --lib -j 1 -- --include-ignored --test-threads=2
```

Без флага адаптер выбирается автоматически. Явный флаг фиксирует бэкенд.
Пример рисует мишень 1920 × 1080. В `Opaque3d` выводятся 2 304 экземпляра
квадрата с проверкой глубины и расчётом освещения. В `World2d` выполняется
наложение с прозрачностью в четверти кадра. Цвет обоих участков проверяется
через RGBA8 после серии. При недоступных метках выполняется проверка пикселей
с выводом причины отсутствия замеров.

Первые 24 кадра идут на прогрев. Для следующих 120 считаются медиана
и p95 по рангу `ceil(0.95 * n)`. У каждого интервала своё число пригодных
наблюдений `n`. Это синтетическая нагрузка без показа окна. Для бюджета
целевой сцены нужны её отдельный прогон и согласованная конфигурация машины.

Статус API `CodeOnly`. В редакторе `Unavailable` до подключения меток к панели
диагностики.

## Запечённая 3D LUT

В `Renderer` и `OffscreenRenderer` таблица по умолчанию выключена.
Подготовьте её один раз через `CookedColorLut::bake`. Сохраните
`as_bytes()` в ресурсах приложения. При запуске проверьте данные через
`from_bytes`, загрузите их на устройство и сохраните `GpuColorLut`.

```rust,no_run
use yuyib_render::{ClearColor, ColorPostProcess, CookedColorLut, OffscreenRenderer, RenderViewport};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let baked = CookedColorLut::bake(33, |[r, g, b]| [r * g * b, (1.0 - r) * b, g])?;
let table = CookedColorLut::from_bytes(baked.as_bytes())?;
let mut gpu = OffscreenRenderer::new(1280, 720)?;
gpu.set_color_post_process(Some(ColorPostProcess::filmic().with_alpha_preservation(true)));
let look = gpu.upload_color_lut(&table)?;
gpu.set_color_lut(Some(&look))?;

let left = RenderViewport::new(0, 0, 640, 720)?;
for _ in 0..3 {
    let mut result = Ok(Ok(()));
    gpu.render_frame(ClearColor::linear(0.25, 0.5, 0.75, 0.5), |frame| {
        result = frame.with_viewport(left, |view| view.set_view_color_lut(None));
    });
    result??;
}
gpu.set_color_lut(None)?;
gpu.resize(1920, 1080)?;
gpu.set_color_lut(Some(&look))?;
# Ok(())
# }
```

Слева остаётся изображение без LUT. Справа применяется загруженная таблица.
До создания конвейеров выберите режим HDR и запросите `color_target_format()`.
При включённой постобработке сцена рисуется в `Rgba16Float`.
Для захвата `OffscreenRenderer::color_format()` всегда возвращает
линейный `Rgba8Unorm`. Без постобработки отрисовка идёт прямо в цель.

### Цвет и порядок

1. Отрицательные компоненты сцены обрезаются до нуля. Затем применяются
   bloom, экспозиция, тональное отображение и `ColorGradeConfig`.
2. Вход и выход таблицы лежат в диапазоне от 0 до 1 в линейном RGB дисплея
   с первичными цветами sRGB. Координаты ограничены центрами крайних
   текселей. Выборка трилинейная по трём осям одной текстуры D3.
3. FXAA обрабатывает результат. Запись в sRGB-цель кодирует RGB автоматически.
   Альфа по умолчанию равна единице. `with_alpha_preservation(true)`
   сохраняет альфу сцены, включая ноль. RGB считается прямым, без умножения
   на альфу. Для предумноженных данных подготовьте прямой RGB заранее.

Одна глобальная LUT использует существующий проход без дополнительной
полноэкранной цели. Без таблицы шейдер обходится без выборки D3.
`set_view_color_lut` переопределяет выбор внутри текущего прямоугольника
на один кадр. Каждый участок пересечения с областью bloom рисуется
с отсечением и читает исходную сцену. При наложении нескольких LUT
побеждает последняя область. Для изоляции bloom см. `add_bloom_view`.

### Данные и ограничения

Формат YLUT версии 1 использует порядок байтов от младшего к старшему.
Заголовок занимает 16 байт.

| Смещение | Поле | Значение |
| --- | --- | --- |
| 0 | 4 байта | ASCII `YLUT` |
| 4 | u16 | Версия 1 |
| 6 | u8 | 1, линейный RGB дисплея |
| 7 | u8 | 1, `Rgba16Float` |
| 8 | u32 | Ребро N от 2 до 64 включительно |
| 12 | u32 | CRC-32 IEEE данных после заголовка |

Дальше идут ровно N³ узлов по 8 байт. Быстрее всего меняется R, затем G,
затем B. Шаг по каждой оси равен `1 / (N - 1)`. Каналы RGB хранятся как
неотрицательные binary16 от 0 до 1, четвёртое значение всегда `0x3c00`.
При запекании значения вне диапазона, NaN и бесконечность дают
`InvalidSample` с номером узла и канала. Округление идёт к ближайшему
значению с выбором чётного при равенстве. Ноль записывается со знаком плюс.

Файл занимает до 2 097 168 байт. До чтения внешнего файла ограничьте
его размер константой `MAX_COLOR_LUT_BYTES`. Парсер до выделения копии
проверяет заголовок, точную длину, контрольную сумму и все узлы.
Одна текстура занимает до 2 097 152 байт без накладных расходов драйвера.
При превышении предела D3 устройства возвращается `DeviceLimit`.

Рендерер удерживает одну выбранную таблицу и до четырёх переопределений
на кадр. Пятое даёт `TooManyViews`. Чужое устройство даёт `WrongDevice`.
Установка LUT без HDR и переопределение на отдельной цели
`with_render_target` дают `PostProcessDisabled`. Снять глобальную LUT
можно в любом режиме. Ошибка сохраняет прежний выбор. Смена размера,
экспозиции, bloom или FXAA сохраняет глобальную LUT. Отключение HDR
снимает выбор. Клоны дескриптора делят одну текстуру. Повторный
`upload_color_lut` выделит новую. После удаления последнего владельца
и завершения команд WGPU освобождает текстуру.

### Проверка LUT на Windows

```sh
cargo run --locked --release -p yuyib-render -j 1 --example color_lut -- --dx12
cargo run --locked --release -p yuyib-render -j 1 --example color_lut -- --vulkan
cargo test --locked --release -p yuyib-render -j 1 --lib --example color_lut -- --include-ignored --test-threads=2
```

Пример сверяет каждый канал с формулой на CPU с допуском в одну ступень
RGBA8. После отключения таблицы весь кадр должен совпасть побайтно.
В каждой серии 24 кадра прогрева и 120 замеров при 1920 × 1080. Время
`render_frame` на CPU и аппаратные метки GPU выводятся отдельно.
В интервал GPU входят очистка, градиент и постобработка. Загрузка LUT,
захват и сравнение выполняются вне серии. Это измерение синтетической
нагрузки. Статус API `CodeOnly`, поддержка редактора `Unavailable`.

## HDR bloom

По умолчанию рендерер рисует прямо в цель. Для пиксельной графики 2D
оставьте этот режим. `ColorPostProcess::filmic()` включает HDR и ACES,
а свечение подключается отдельно через `with_bloom`.

```rust,no_run
use yuyib_render::{
    BloomConfig, BloomThresholdMode, ClearColor, ColorPostProcess, OffscreenRenderer,
    RenderViewport,
};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut gpu = OffscreenRenderer::new(1920, 1080)?;
let fixed = BloomConfig::new(1.0, 0.0, 0.15)?;
assert_eq!(fixed.threshold_mode(), BloomThresholdMode::Fixed);
let adaptive = fixed.with_threshold_mode(BloomThresholdMode::Adaptive {
    multiplier: 3.0,
    maximum: 4.0,
})?;
let hdr = ColorPostProcess::filmic().with_bloom(adaptive);
let left = RenderViewport::new(0, 0, 960, 1080)?;
let right = RenderViewport::new(960, 0, 960, 1080)?;
for ev in [-1.0, 0.0, 1.0] {
    gpu.set_color_post_process(Some(hdr.with_exposure_ev(ev)?));
    let mut results = [Ok(Ok(())); 2];
    gpu.render_frame(ClearColor::default(), |frame| {
        results = [left, right].map(|area| {
            frame.with_viewport(area, |view| {
                // Здесь запишите команды отрисовки вида.
                view.add_bloom_view()
            })
        });
    });
    for result in results {
        result??;
    }
}
gpu.set_color_post_process(Some(hdr.without_bloom()));
# Ok(())
# }
```

### Порог свечения

- `Fixed` сохраняет прежний порог для наибольшего канала RGB сцены
  до экспозиции. Так работают `BloomConfig::new` и `street_city`.
- `Adaptive` измеряет текущий вид на GPU. Сетка содержит до 32 × 32 ячеек,
  максимум `MAX_BLOOM_METER_SAMPLES` выборок. Для каждой берётся центральный
  тексель, отрицательные каналы обрезаются до нуля. Яркость Rec. 709
  в линейном RGB умножается на `2^EV` и ограничивается сверху `maximum`.
  Среднее умножается на `multiplier` и ограничивается интервалом от
  `threshold` до `maximum`. Порог применяется к наибольшему каналу уже
  с учётом экспозиции. Свечение возвращается в линейные единицы сцены
  и добавляется перед тональным отображением. Экспозицию задаёт приложение.
  Истории кадров и чтения на CPU нет. Мелкие детали могут не попасть в сетку.
- `soft_knee` задаёт ширину мягкого перехода как долю текущего порога.
  При нуле сигналы до порога включительно не дают свечения. Для четырёх
  уровней сложения адаптивный режим ограничивает вклад канала при извлечении
  значением 16 376, чтобы сумма помещалась в `Rgba16Float`.

`BloomConfig::new` требует конечные неотрицательные порог и интенсивность
и `soft_knee` от 0 до 1. Нарушение даёт `ColorPostProcessError::InvalidBloom`.
Для `Adaptive` применяются дополнительные проверки конечных значений.

| Параметр | Допустимо | Ошибка `BloomError` |
| --- | --- | --- |
| `threshold` | `[1/256, 64)` | `InvalidMinimum` |
| `maximum` | `(threshold, 64]` | `InvalidMaximum` |
| `multiplier` | `[1, 16]` | `InvalidMultiplier` |
| `intensity` | `[0, 16]` | `InvalidIntensity` |

### Границы и стоимость

Без регистраций bloom работает со всем кадром. Первый успешный
`add_bloom_view()` ограничивает эффект перечисленными областями до конца
этого кадра. Каждый вид получает свой порог и пирамиду. Области могут
соприкасаться. Пересечение даёт `OverlappingViews`, пятая область даёт
`TooManyViews` при `MAX_BLOOM_VIEWS = 4`. Выключенный эффект и отдельная
цель `with_render_target` дают `Disabled`. Ошибки сохраняют предыдущие
регистрации. Если включён FXAA, ограничьте его отдельно через
`add_fxaa_view()`, чтобы он не смешивал цвета соседних камер.

На область приходятся четыре текстуры по 8 байт на тексель. Размер каждой
оси на уровне `i` равен `max(1, size >> i)`, где `i` от 1 до 4. Для
1920 × 1080 это 5 507 520 байт плюс 112 байт параметров без общей цели HDR
и накладных расходов драйвера. При неизменных размерах текстуры используются
повторно. На вид приходится один проход извлечения, три уменьшения и три
сложения при увеличении. Только `Adaptive` добавляет одну вычислительную
группу из 256 потоков. После отключения bloom и завершения команд WGPU
освобождает пирамиды.

### Проверка bloom на Windows

```sh
cargo run --locked --release -p yuyib-render -j 1 --example hdr_bloom -- --dx12
cargo run --locked --release -p yuyib-render -j 1 --example hdr_bloom -- --vulkan
cargo test --locked --release -p yuyib-render -j 1 --example hdr_bloom -- --include-ignored --test-threads=2
```

Пример сверяет RGBA8 до и после отключения, слабый и яркий источники,
смену фона и влияние соседнего вида в 1920 × 1080 и 1001 × 641.
При раздельном bloom правый вид должен совпасть побайтно при замене
источника слева. Для каждого режима в 1080p идут 24 кадра прогрева
и 120 замеров. CPU и аппаратные метки GPU дают отдельные p50, p95 и p99.
Захват и сравнение пикселей выполняются вне серии. Без аппаратных меток
пример выводит причину. Результат относится к тестовым прямоугольникам.
Статус API `CodeOnly`, настройка в редакторе `Unavailable`.

## FXAA для отдельной камеры

Если рядом с 3D-камерой находится пиксельная 2D-карта, включите FXAA
и зарегистрируйте только 3D-вид. Делайте это в каждом кадре. По умолчанию
FXAA выключен. При включённом FXAA без регистраций фильтруется весь кадр.

```rust,no_run
use std::error::Error;
use yuyib_render::{
    ClearColor, ColorPostProcess, FxaaConfig, OffscreenRenderer,
    RenderFrame, RenderGraph, RenderViewport,
};

fn draw_views(
    frame: &mut RenderFrame<'_>,
    scene: &mut RenderGraph,
    sprites: &mut RenderGraph,
) -> Result<(), Box<dyn Error>> {
    let [width, height] = frame.draw_size();
    let split = width / 2;
    let left = RenderViewport::new(0, 0, split, height)?;
    let right = RenderViewport::new(split, 0, width - split, height)?;
    frame.with_viewport(left, |view| -> Result<(), Box<dyn Error>> {
        view.add_fxaa_view()?;
        scene.execute(view)?;
        Ok(())
    })??;
    frame.with_viewport(right, |view| sprites.execute(view))??;
    Ok(())
}

# fn main() -> Result<(), Box<dyn Error>> {
# let mut scene = RenderGraph::new();
# let mut sprites = RenderGraph::new();
let mut gpu = OffscreenRenderer::new(1001, 641)?;
let hdr = ColorPostProcess::filmic().with_alpha_preservation(true);
gpu.set_color_post_process(Some(hdr.with_fxaa(FxaaConfig::street_city())));
let mut result = Ok(());
gpu.render_frame(ClearColor::default(), |frame| {
    result = draw_views(frame, &mut scene, &mut sprites);
});
result?;
# Ok(())
# }
```

`view.add_fxaa_view()?` берёт текущую область рисования. Если прямоугольник
уже известен, вызовите `frame.add_fxaa_region(left)?` в основном кадре
вместо регистрации внутри камеры. Координаты задаются в физических пикселях
от начала поверхности. Для регистрации не нужна отдельная цель глубины.

Первая успешная регистрация ограничивает FXAA указанными областями до конца
кадра. Качество `Low`, `Medium` или `High` общее. Фильтр читает результат
тонального отображения, коррекции цвета и LUT. На границах он ограничивает
как диагональные выборки, так и все четыре текселя каждой интерполяции.
Вне областей пиксели совпадают с кадром без FXAA при тех же настройках HDR.
Альфа сохраняется везде при `with_alpha_preservation(true)`.

Области bloom и FXAA независимы. Если используется bloom, зарегистрируйте
`view.add_bloom_view()?` в той же камере, чтобы свечение не попадало на
спрайты до сглаживания. Переключение FXAA не отключает тональное отображение
и цветокоррекцию 2D. Для прямого вывода без постобработки используйте
`set_color_post_process(None)`.

### Границы и стоимость FXAA

- `FxaaError::Disabled` возвращается для цели без FXAA, включая отдельную
  цель `with_render_target`. Для продолжения без фильтра выберите
  `without_fxaa()` до записи кадра.
- `InvalidViewport` сохраняет причину `OutsideSurface` или `OutsideParent`,
  если прямоугольник выходит за поверхность или текущий вид.
- `OverlappingViews` означает пересечение хотя бы на один пиксель.
  Касание границ разрешено. Пятая область превышает лимит
  `MAX_FXAA_VIEWS = 4` и даёт `TooManyViews`. Ошибки сохраняют уже принятые
  области. Без успешных регистраций включённый FXAA остаётся полноэкранным.
- Один проход на весь кадр и одна промежуточная текстура формата цели
  независимо от числа областей. Для RGBA8 и BGRA8 в 1920 × 1080 текстура
  занимает 8 294 400 байт без выравнивания драйвера. Буфер параметров
  занимает 80 байт. За кадр записываются 16 байт заголовка и по 16 байт
  на область. Отдельных текстур FXAA для камер нет.

### Проверка FXAA на Windows

```sh
cargo run --locked --release -p yuyib-render -j 1 --example fxaa_views -- --dx12
cargo run --locked --release -p yuyib-render -j 1 --example fxaa_views -- --vulkan
cargo test --locked --release -p yuyib-render -j 1 --lib --example fxaa_views -- --include-ignored --test-threads=2
```

[Пример](examples/fxaa_views.rs) рисует пересекающиеся яркие полосы
с проверкой глубины и шахматные спрайты с прозрачной линией. При 1920 × 1080
и 1001 × 641 он сравнивает камеру с отдельным кадром, меняет соседний цвет
и скрывает геометрию. Промежуточные оттенки должны появиться на диагоналях.
У 2D-вида и альфы допустимая разница с кадром без FXAA равна нулю.
Для отдельной камеры с тем же ограничением требуется побайтовое совпадение.
При сравнении с прежней аппаратной интерполяцией допускается одна ступень
RGBA8 на округление.

Для каждого режима в 1080p пример выводит p50, p95 и p99 по 120 кадрам
после 24 кадров прогрева. CPU и аппаратные метки GPU измеряются отдельно.
Время включает всю сцену и постобработку. Захват и сравнение выполняются
вне замера. Статус API `CodeOnly`. В редакторе `Unavailable`, поскольку
прямоугольники задаются при записи кадра и не сохраняются в сцене.
