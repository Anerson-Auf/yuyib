Разбивает статические примитивы после импорта GLB или glTF. Шаг выполняется
явно на CPU до построения коллизий, вычисления границ и публикации модели.

```rust
use yuyib_gltf::{ImportOptions, MeshSplitLimits, import_scene_bytes_embedded};
use yuyib_model::MeshPrimitiveRef;

# fn prepare(glb: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
let mut asset = import_scene_bytes_embedded(glb, ImportOptions::default())?;
let report = asset.split_static_primitives(MeshSplitLimits {
    max_bytes_per_part: 2 * 1024 * 1024,
    ..Default::default()
})?;
for part in report.parts_for(MeshPrimitiveRef::new(0, 0)) {
    let output = &asset.model.meshes()[part.output.mesh].primitives()[part.output.primitive];
    assert_eq!(output.indices().len(), part.triangles.len() * 3);
}
# Ok(())
# }
```

Первое разбиение полной модели сохраняет соответствие с номерами мешей
и примитивов документа. Сцены, узлы, матрицы и каналы анимации перемещения,
поворота и масштаба остаются прежними. Несколько узлов используют один набор
частей. [Правила разбиения и бюджеты](yuyib_model::Model::split_static_primitives)
применяются ко всей модели за один вызов. Для первичной загрузки действуют
отдельные [`ImportLimits`](crate::ImportLimits).

## Кэш и отрисовка

Метод подходит и для результата [`import_scene_bytes_cached`](crate::import_scene_bytes_cached)
или [`import_scene_bytes_cached_at`](crate::import_scene_bytes_cached_at).
Ключ и схема 2 прежние. В кэше остаётся исходная модель, бюджеты каждого
вызова независимы. [`encode_imported_asset`](crate::encode_imported_asset)
может записать уже разделённую геометрию со сценой и отчётом импорта.
Карту соответствий [`MeshSplitReport`] храните отдельно. Её адреса относятся
к модели на входе конкретного вызова.

Часть становится отдельным примитивом со своими потоками. Это уменьшает
единицу загрузки и может увеличить число команд отрисовки. Деление одного
GPU draw на диапазоны индексов оставило бы исходный буфер целым. Лимит
байт части учитывает исходные потоки, включая веса смешивания. Размер
буферов GPU, время кадра и порядок сортировки прозрачных поверхностей
зависят от рендера. Автоматический путь `GltfSceneLoad` остаётся прежним.

# Errors

[`StaticMeshSplitError`] возвращается до изменения ресурса при наличии
скинов, морфов, каналов весов, неверной ссылки узла или ошибки геометрии.
`IncompleteImport` означает пропуски в предпросмотре. По компактной модели
без исходного документа нельзя гарантировать нумерацию полностью пропущенных
мешей. Для проверки скелета и анимации выбирайте строгий импорт или
[`ImportOptions::skeletal`](crate::ImportOptions::skeletal). Ранее отброшенные
политикой `StaticPreview` данные восстановить невозможно.

## Воспроизведение

```text
cargo run --release --locked -p yuyib-gltf -j 1 --example split_static
cargo run --release --locked -p yuyib-gltf -j 1 --example split_static -- --bench
```

Пример создаёт GLB в памяти и загружает сетку из 66 049 вершин с индексами
`u32`, нормалями, тангентами и UV 0 и 7. Два узла ссылаются на один меш.
Режим `--bench` добавляет сетку из 1 050 625 вершин с бюджетами `8 МиБ`
и `1 МиБ` на часть. На каждой сетке сверяются все углы треугольников. Затем
пример уменьшает допустимое число повторных копий на одну и проверяет отказ
с сохранением исходного буфера. Медианы импорта, разбиения и отказа за семь
повторов исключают генерацию и сравнение данных. Статус редактора `CodeOnly`.
