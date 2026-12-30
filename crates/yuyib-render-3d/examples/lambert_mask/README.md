# Маска Lambert в Game3dScene

`Game3dShading::Lambert` принимает `AlphaMode::Mask` для однотонного материала и текстуры базового цвета на UV0. Для освещения нужны нормали. Статус `CodeOnly`. Пример использует одну текстуру с разными порогами.

```rust
use yuyib_model::{AlphaMode, Material, ModelTextureIndex, TextureBinding};
use yuyib_render_3d::{Game3dSceneConfig, Game3dShading, StandardMaterial3d};

let config = Game3dSceneConfig::new(512)?.with_shading(Game3dShading::Lambert);
let solid = Material::new()
    .with_base_color_factor([1.0, 0.5, 0.25, 0.5])
    .with_alpha_mode(AlphaMode::Mask { cutoff: 0.5 });
let textured = solid.clone()
    .with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0))
    .with_double_sided(true);
let material = StandardMaterial3d::from_model_material_for_lambert(&textured)?;
assert_eq!(material.alpha_cutoff(), Some(0.5));
```

В модель передайте `solid` или `textured`. `Game3dScene` выполняет преобразование при подготовке. Для низкоуровневого вызова `LitMeshInstance3d::new` используйте `material.lit_material()`. При одиночной текстурной отрисовке множитель задаёт `TexturedLitMaterial3d`, а порог берётся из экземпляра.

Альфа текстуры умножается на альфу материала. Без текстуры участвует только множитель. При значении строго ниже порога цвет и глубина остаются прежними. Равенство проходит. Записываются освещённый RGB, полученная альфа и глубина без смешивания. Порог 0 пропускает даже нулевую альфу, порог 1 требует единицу. Двусторонний материал разворачивает нормаль обратной стороны.

## Проверка

```powershell
cargo +1.101.0 run --release --locked -p yuyib-render-3d --example lambert_mask -j 1 -- --dx12
cargo +1.101.0 run --release --locked -p yuyib-render-3d --example lambert_mask -j 1 -- --vulkan
cargo +1.101.0 test --release --locked -p yuyib-render-3d --example lambert_mask -j 1 -- --include-ignored --test-threads=1 --nocapture
```

[Пример](../lambert_mask.rs) строит 16 полос, обычный и зеркальный экземпляры. При загрузке по три примитива за кадр `preserve_imported_sampling()` сохраняет точечную выборку текстуры 8 × 1. [Проверка](verify.rs) сравнивает каждый канал RGBA8 с расчётом на CPU с допуском в один уровень. У двух камер 256 × 256 и 128 × 128 альфа и 32 бита глубины должны точно совпасть с PBR. После сброса кэша проверка повторяется со штатной фильтрацией без сравнения с точечной выборкой.

Для однотонной полосы тесты меняют альфу на один шаг `f32` в обе стороны от 0,5. Для текстуры так же меняют порог. Ошибка на четвёртом примитиве блокирует рисование незавершённой модели. После исправления заново поставьте подготовленные текстуры в очередь.

В 1080p пример рисует 289 экземпляров. На кадр приходится 578 вызовов рисования за два прохода. По 24 кадра прогрева и 120 замеров на `Opaque` и `Mask`. CPU измеряет `render_frame`, GPU использует аппаратные метки. Чтение пикселей вынесено из замеров. При отсутствии меток выводится статус устройства.

На RTX 4080 SUPER в Windows с драйвером 610.88 получены следующие медианы по трём сериям. Время в миллисекундах, без установки бюджета кадра.

| API | Режим | CPU p50 | CPU p95 | GPU p50 | GPU p95 |
| --- | --- | ---: | ---: | ---: | ---: |
| DX12 | Opaque | 2,5718 | 3,1913 | 0,0307 | 0,0328 |
| DX12 | Mask | 2,2846 | 2,7931 | 0,0317 | 0,0328 |
| Vulkan | Opaque | 0,8573 | 1,0661 | 0,0236 | 0,0246 |
| Vulkan | Mask | 0,8544 | 1,0542 | 0,0246 | 0,0256 |

## Границы

- Порог и альфа маски конечны и лежат в диапазоне от 0 до 1. RGB конечен и неотрицателен. Ошибки `InvalidAlphaCutoff` и `InvalidBaseColorFactor` при подготовке содержатся в `LitSceneRenderError::Material` с индексами меша и примитива.
- `Blend` возвращает `AlphaModeUnsupported`. Строгий `from_model_material` также отклоняет маску. Передача маски в `StandardRenderer3d` без света возвращает `AlphaMaskRequiresLighting`. Для UV1 и выше действует `BaseTextureUvSetUnsupported`.
- Порог занимает свободную компоненту в блоке параметров размером 176 байт. Для каждого из двух путей Lambert доступны четыре варианта растеризации маски. Они создаются при первом обращении и не зависят от порога. У `Opaque` отдельный фрагментный шейдер.
- Текстурный пакет вмещает 512 вызовов. Однотонный примитив требует отдельного прохода. Действуют прежние пределы каждого рендерера за кадр, восемь значений камеры и 65 536 записей отрисовки. Превышение возвращает `UniformRingFull`.
