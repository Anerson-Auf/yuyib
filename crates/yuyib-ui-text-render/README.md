# Обновление атласа глифов

`TextGlyphRenderer::upload_atlas` загружает весь RGBA8-атлас. На следующих кадрах
передайте тот же `GpuGlyphAtlas` и текущий `GlyphAtlas` в `update_atlas`.
Сигнатуры для `RenderFrame` сохранены. Этот же путь используют подписи
`ApplicationUi` при перестройке дерева и редактируемое поле `NativeTextInput`.

```rust
use yuyib_render::RenderFrame;
use yuyib_ui_text_render::{
    AtlasUpload, GpuGlyphAtlas, TextAtlasFrame, TextGlyphDrawOptions,
    TextGlyphRenderer, TextGpuRenderError, TextRasterizer,
};

fn paint(
    frame: &mut RenderFrame<'_>,
    renderer: &mut TextGlyphRenderer,
    resident: &mut GpuGlyphAtlas,
    rasterizer: &TextRasterizer,
    text: &TextAtlasFrame,
    options: TextGlyphDrawOptions,
) -> Result<AtlasUpload, TextGpuRenderError> {
    renderer.update_and_draw(frame, resident, rasterizer.atlas(), text, options)?;
    Ok(resident.last_upload())
}
```

Для нескольких подписей сначала растеризуйте их, затем один раз вызовите
`update_atlas` и рисуйте через `draw` с нужными областями отсечения.
Передавайте списки из того же источника. Совпадение размеров не проверяет
содержимое по UV. `glyphs_added` относится только к одному вызову растеризации.
После ошибки часть глифов может уже находиться в кэше. Выполните синхронизацию
перед следующим рисованием, даже если тогда `glyphs_added` равен нулю.

## Два шрифта в одном атласе

Подготовьте [упорядоченный набор](../yuyib-ui-text/README.md#смешанные-подписи-и-поля)
один раз. Движок и растеризатор используют одни байты и индексы начертаний.
Каждый хранит свой кэш. Для смены набора создайте новую пару и заново
измерьте подписи.

```rust
use yuyib_ui_text::{FontSet, FontSource, TextEngine, TextLayoutOptions, TextLimits};
use yuyib_ui_text_render::{GlyphAtlasConfig, TextAtlasFrame, TextColor, TextRasterizer};

fn label(fonts: FontSet) -> Result<(TextRasterizer, TextAtlasFrame), Box<dyn std::error::Error>> {
    let source = FontSource::Set(fonts);
    let mut engine = TextEngine::from_source(source.clone(), TextLimits::default())?;
    let mut raster = TextRasterizer::from_source(source, GlyphAtlasConfig::default())?;
    let layout = engine.shape("Слой א", TextLayoutOptions::default())?;
    let frame = raster.rasterize(&layout, TextColor::white())?;
    Ok((raster, frame))
}
```

Даже повторный вызов `FontSet::new` с теми же путями создаёт самостоятельный
снимок. `TextRenderError::FontSetMismatch` отклоняет чужую раскладку до
изменения кэша и атласа. Та же проверка действует при смешении набора
и одиночного источника.

```powershell
$env:RUST_TEST_THREADS = "2"
$primary = Join-Path $env:WINDIR 'Fonts/consola.ttf'
$fallback = Join-Path $env:WINDIR 'Fonts/arial.ttf'
cargo +1.101.0 run --release --locked -p yuyib-ui-text-render --example font_fallback -j 1 -- $primary $fallback --bench
cargo +1.101.0 test --locked -p yuyib-ui-text --lib -j 1 fonts:: -- --include-ignored
cargo +1.101.0 test --locked -p yuyib-ui-text-render --lib -j 1 font_tests:: -- --include-ignored
```

`font_fallback` открывает только два указанных файла. Первому поручена
кириллица, второму иврит. Пример проверяет каретку, выделение и попадание
в текст при синтетическом предварительном вводе. Без окна он считывает
кадры 320 × 80 с аппаратного Vulkan или DX12. Пример считает видимые пиксели
внутри выделения и сравнивает кадр с полной загрузкой заново заполненного
атласа побайтно. Подтверждение и отмена правки используют уже загруженные
глифы. `--bench` дополнительно измеряет 1000 раскладок и растеризаций
для одной подписи и для 128 повторов без передачи на GPU. Тесты Windows
дополнительно используют Arial Bold, Cambria и Segoe UI Emoji.

Для проверки конкретного бэкенда запустите `atlas_updates` с `--fallback`.
В этом режиме в названии слоя после кириллицы появляется иврит. Каждый
кадр проверяет выбор источников, совпадение частичной и полной загрузок
и неизменность пикселей 42 ранее отрисованных подписей.

```powershell
$primary = Join-Path $env:WINDIR 'Fonts/consola.ttf'
$fallback = Join-Path $env:WINDIR 'Fonts/arial.ttf'
foreach ($api in 'vulkan', 'dx12') {
    cargo +1.101.0 run --release --locked -p yuyib-ui-text-render --example atlas_updates -j 1 -- $api $primary --fallback $fallback
    if ($LASTEXITCODE) { throw "Ошибка проверки $api" }
}
```

## Что отправляется на GPU

| `GpuGlyphAtlas::last_upload()` | Записи в очередь |
| --- | --- |
| `Unchanged` | 0, снимок уже загружен |
| `Partial` | Один прямоугольник на каждую изменённую полку |
| `Full` | Первичная или явно запрошенная полная загрузка |
| `Replaced` | Полная загрузка в новую текстуру при отсутствии общей сохранённой версии |

`bytes()` считает байты записанных текселей RGBA8, включая зазоры внутри
прямоугольника. `writes()` считает вызовы `Queue::write_texture`.
Выравнивание драйвера, геометрия и чтение результата в эти числа не входят.
Если хост вообще пропустил вызов, остаётся статистика последней операции.

- История хранит до `MAX_ATLAS_CHANGES` (64) последних вставок, без копий
  пикселей. Каждая GPU-копия помнит свой снимок. В пределах истории
  обновление читает исходные строки с шагом `4 * width` без промежуточного
  буфера приложения. Прямоугольники разных полок не пересекаются.
- Клон копирует CPU-пиксели, сохраняя исходную версию. После расхождения
  клонов, подмены атласа того же размера, отката или утраты истории новая
  текстура сохраняет уже записанные проходы кадра. Старая может оставаться
  на GPU до завершения их команд. Ограничивайте число замен в одном кадре.
- `update_atlas_with_mode` с `AtlasUpdateMode::Full` принудительно отправляет
  все пиксели. Для собственного прохода WGPU используйте `new_for_gpu`,
  `create_atlas`, `update_atlas_with_mode` и `draw_in_pass`. Передавайте
  парные устройство и очередь, формат цели и её полный размер.
  Этот конструктор закрепляет текстуры за одним экземпляром рендерера.
  Для `RenderFrame` используйте `new` или `new_for_frame`. Отправкой
  команд и временем жизни кадра управляет хост.

## Бюджеты и отказ

По умолчанию атлас 2048 × 2048 занимает 16 МиБ. Пределы составляют
32 МиБ на атлас, 32 768 регионов, 64 МиБ на весь набор шрифтов и 100 000
квадов за вызов. Даже для пустого обновления действует лимит на весь атлас.
Один вызов ставит в очередь до 64 записей и не больше объёма атласа.

`InvalidBitmap`, `AtlasSizeOverflow`, `GlyphTooLarge`, `GlyphCacheFull` и
`AtlasFull` оставляют отклонённую вставку вне снимка. `InvalidLimits`, `AtlasTooLarge`,
`AtlasDimensionUnsupported`, `RowPitchOverflow`, `AtlasSizeChanged` и
`DeviceMismatch` сохраняют прежнюю GPU-копию и статистику. При изменении
размера вызовите `upload_atlas`, при смене устройства создайте заново
рендерер и текстуру. `update_and_draw` проверяет геометрию до обновления.
Изменения поступают в очередь WGPU. Хост управляет отправкой команд,
ожидает завершения работы GPU при необходимости и восстанавливает ресурсы
при потере устройства.

## Воспроизведение на Windows

Передайте путь к одному файлу шрифта с кириллицей. Пример не сканирует
каталоги, не открывает окно и отклоняет программный адаптер. При отсутствии
требуемого бэкенда запуск вернёт ошибку.

```powershell
$env:RUST_TEST_THREADS = "2"
$font = Join-Path $env:WINDIR 'Fonts/segoeui.ttf'
foreach ($api in 'vulkan', 'dx12') {
    cargo +1.101.0 run --release --locked -p yuyib-ui-text-render --example atlas_updates -j 1 -- $api $font --bench
    if ($LASTEXITCODE) { throw "Ошибка проверки $api" }
}
cargo +1.101.0 test --locked -p yuyib-ui-text-render --lib -j 1 -- --include-ignored
cargo +1.101.0 test --locked -p yuyib-app --lib --features ui-text -j 1 text_input::tests::atlas:: -- --include-ignored
```

`atlas_updates` создаёт две GPU-копии с 42 видимыми подписями ячеек.
Через каждые четыре кадра меняется название слоя. Пример побайтно
сравнивает 20 пар изображений, считанных с GPU. Проверяет неизменность
координат ячеек, смену заголовка и отсутствие записей на 15 статичных кадрах.
Каждый бэкенд сравнивается со своей полной загрузкой. Показаны два объёма
полной записи, за все кадры и отдельно за пять кадров с новыми глифами.
Начальные две передачи по 16 МиБ учитываются отдельно.

`--bench` делает по 1000 обновлений атласа 512 × 512. Размер вставки один
тексель. В первом прогоне 10 вставок, в двух остальных по 1000 с частичной
и принудительной полной записью. Замер включает вставки, отправку группами
по 16 обновлений и ожидание GPU. Время подготовки шрифта, первичной загрузки
и чтения изображения исключено.
