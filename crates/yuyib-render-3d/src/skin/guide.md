## Как включить направленные тени

Для мира выберите `Game3dShading::Pbr`. Перед извлечением снимка передайте в
`Game3dScene::with_directional_shadow` политику `DirectionalShadowPolicy`.
Метод `with_far_cascade` добавляет второй охват. Без политики меши рисуются
только в цвете. Свет, камера и фильтр `ViewMask` берутся из снимка.

Подготовьте `GltfAnimationPreviewGpu` на устройстве сцены через `prepare_for_frame`.
Когда загрузка завершится, передавайте позу той же импортированной модели.
Пример для одного вида и корня в мировых координатах

```rust,no_run
use yuyib_assets::Assets;
use yuyib_ecs::ViewMask;
use yuyib_gltf::AnimationSnapshot;
use yuyib_model::Model;
use yuyib_render::RenderFrame;
use yuyib_render_3d::{
    Game3dScene, Game3dSceneStats, GltfAnimationPreviewGpu, SceneSnapshot3d,
};

fn draw(
    frame: &mut RenderFrame<'_>,
    scene: &mut Game3dScene,
    models: &Assets<Model>,
    view: &SceneSnapshot3d,
    mesh: &GltfAnimationPreviewGpu,
    pose: &AnimationSnapshot,
    root: [f32; 16],
) -> Result<Game3dSceneStats, Box<dyn std::error::Error>> {
    let skin = mesh.skin_draw(pose, root)?.with_view_mask(ViewMask::ALL);
    Ok(scene.draw_snapshot_with_skins(frame, models, view, &[skin])?)
}
```

В профиле 3D вызов `AnimatedCharacter3d::skin_draw(root)` использует текущую позу.
Передавайте экземпляр один раз. Для второй камеры возьмите другой снимок.
При смене вида общая карта глубины перезаписывается. Дополнительного получателя
через `Game3dScene::directional_shadow` рисуйте сразу после соответствующего вида.

## Что участвует в проходах

- По умолчанию выбран слой `BASE`. Методы `with_view_mask` и `with_visibility`
  действуют и на цвет, и на глубину. Метод `with_cast_shadows(false)` отключает
  только отбрасывание тени. Передавайте и меши за краем кадра, если их тень видна.
- Матрица положения равна произведению корня, мировой матрицы узла и взвешенной
  палитры костей. Одна запись палитры обслуживает все части узла и оба каскада.
- Непрозрачные части и `MASK` пишут глубину. Для текстур используется UV0.
  Вырезы по альфа-каналу одинаковы в обоих проходах. Однотонные части
  отбрасывают тень и сохраняют плоское освещение. Текстурные также принимают тень.
- `BLEND` смешивается с прозрачными примитивами мира от дальних к ближним
  по центру вершин текущей позы. Глубина не записывается. Сортировки отдельных
  треугольников нет.
- Путь принимает скелетные узлы. Активные морфы на них дают `MorphWeights`.
  Статические части и отдельные морфы не входят в этот вызов позы.

## Пределы и проверка

На вызов допускается до 256 входов до фильтрации. Учитывается и общий
`visible_model_limit` мира с наложениями и видимыми экземплярами.
На один рендерер за кадр доступно 4096 записей примитивов и 256 палитр
по 512 матриц. Буферы палитр растут по мере необходимости до 8 МиБ.
Счётчики `stats.skinned` входят в общие команды `draw` и `shadow`.

Незавершённая загрузка возвращает `NotReady`. Ошибки входных данных
возвращаются до записи вида через `Game3dSceneError::Skin`.

- `IncompatiblePose` означает несовпадение числа узлов, индексов палитр
  или длин скелетов. За принадлежность позы модели отвечает вызывающий код.
- `InvalidModelMatrix`, `InvalidInstanceColor` и `InvalidAlphaCutoff`
  указывают на неконечные значения или порог вне диапазона от 0 до 1.
- При `PaletteLimitExceeded` разделите скелет. При `UniformRingFull` проверьте
  указанную категорию и сократите входы, записи примитивов или палитр.
  Превышение общего лимита сцены даёт `VisibleModelLimitExceeded`.

Для редактора это цель `CodeOnly`. Приложение выбирает позу и передаёт
ресурсы GPU на время кадра. Отдельной настройки в инспекторе нет.
Путь от [`crate::GltfAnimationPreviewGpu::skin_draw`] до
[`crate::Game3dScene::draw_snapshot_with_skins`] находится в `yuyib-render-3d`.

Команда `cargo run --release -p yuyib-render-3d --example skinned_shadows -- --bench`
строит шарнирную стойку в памяти, сравнивает два вида и оба слоя глубины
с деформацией на CPU. Замер включает ожидание GPU и чтение RGBA.
Дополнительные проверки на графическом адаптере запускает
`cargo test -p yuyib-render-3d --example skinned_shadows -- --ignored`.
