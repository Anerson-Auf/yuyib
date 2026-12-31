Загружает результат [сборки статической сцены](yuyib_gltf::StaticSceneCookConfig).
Выбор формата явный. Расширение файла значения не имеет.

```no_run
use yuyib_gltf::{MeshSplitLimits, StaticSceneCookConfig};
use yuyib_render_3d::{GltfSceneLoad, GltfSceneLoadConfig};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let limits = MeshSplitLimits {
    max_bytes_per_part: 1024 * 1024,
    ..Default::default()
};
let cook = StaticSceneCookConfig { split: limits, ..Default::default() };
let data = cook.cook(&std::fs::read("hall.glb")?, None)?;
std::fs::write("hall.y3sp", data)?;

let config = GltfSceneLoadConfig::default().with_static_mesh_split(limits);
let mut request = GltfSceneLoad::start_cooked_static("hall.y3sp", config)?;
let progress = request.update();
# Ok(())
# }
```

Метод читает один файл доверенной сборки. Исходный GLB, каталог кэша
и внешние изображения при запуске не нужны. При заданном
[`GltfSceneLoadConfig::with_static_mesh_split`] лимиты проверяют готовые части.
В остальных случаях действует [`yuyib_gltf::MeshSplitLimits::default`].
Превышение лимита приводит к отказу без повторного разбиения.
Размер файла ограничен `ImporterRegistryLimits::max_source_bytes`.

Выбор сцены, границы, обычные и семантические коллайдеры, подготовка
текстур и бюджет публикации работают как при загрузке исходника.
Сводка и исходные диапазоны доступны через
[`LoadedGltfScene::static_mesh_split`](super::LoadedGltfScene::static_mesh_split).
Запись `gltf-static-cooked` в диагностике означает чтение готовых частей.

# Errors

[`GltfSceneLoadStartError::CookedOption`] при попытке задать кэш импорта,
повторное применение материалов или политику импорта кроме `Strict`.
Прочие ошибки запуска те же, что у [`Self::start`]. Неверный формат
и превышение бюджетов дают ошибку фоновой загрузки до публикации.
