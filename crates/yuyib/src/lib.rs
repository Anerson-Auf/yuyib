//! Yuyib is a native-first Rust runtime for Windows applications and 2D/3D games.
//!
//! The facade exposes composable application, ECS, asset, native UI, 2D/3D,
//! gameplay and import modules without hiding their lower-level crates.
//! Windows `WebView2` support remains an explicit `webview` feature so native
//! applications and games do not pay for a browser dependency by default.

#![forbid(unsafe_code)]

#[cfg(feature = "two-d-runtime")]
pub use yuyib_2d as two_d;
#[cfg(feature = "two-d-runtime")]
pub use yuyib_animation as animation;
#[cfg(feature = "two-d-runtime")]
pub use yuyib_tiled as tiled;
#[cfg(feature = "app")]
pub use yuyib_app as app;
#[cfg(feature = "assets")]
pub use yuyib_assets as assets;
#[cfg(feature = "audio")]
pub use yuyib_audio as audio;
#[cfg(feature = "three-d")]
pub use yuyib_character_3d as character_3d;
#[cfg(feature = "character-2d")]
pub use yuyib_character_2d as character_2d;
#[cfg(feature = "three-d")]
pub use yuyib_profile_3d as profile_3d;
#[cfg(feature = "two-d-runtime")]
pub use yuyib_profile_2d as profile_2d;
#[cfg(feature = "core")]
pub use yuyib_core as core;
#[cfg(feature = "ecs")]
pub use yuyib_ecs as ecs;
#[cfg(feature = "game")]
pub use yuyib_game as game;
#[cfg(feature = "two-d-runtime")]
pub use yuyib_game_2d as game_2d;
#[cfg(feature = "three-d")]
pub use yuyib_game_3d as game_3d;
#[cfg(feature = "gameplay")]
pub use yuyib_gameplay as gameplay;
#[cfg(feature = "three-d")]
pub use yuyib_gltf as gltf;
#[cfg(any(feature = "two-d-runtime", feature = "three-d"))]
pub use yuyib_image as image;
#[cfg(any(feature = "ui", feature = "three-d", feature = "gamepad-2d"))]
pub use yuyib_input as input;
#[cfg(feature = "three-d")]
pub use yuyib_model as model;
#[cfg(feature = "three-d")]
pub use yuyib_model_assets as model_assets;
#[cfg(feature = "net")]
pub use yuyib_net as net;
#[cfg(feature = "physics")]
pub use yuyib_physics as physics;
#[cfg(feature = "platform")]
pub use yuyib_platform as platform;
#[cfg(feature = "render")]
pub use yuyib_render as render;
#[cfg(feature = "two-d-runtime")]
pub use yuyib_render_2d as render_2d;
#[cfg(feature = "three-d")]
pub use yuyib_render_3d as render_3d;
#[cfg(feature = "two-d-runtime")]
pub use yuyib_render_texture as render_texture;
#[cfg(feature = "three-d")]
pub use yuyib_scene as scene;
#[cfg(feature = "three-d")]
pub use yuyib_shader as shader;
#[cfg(feature = "source1")]
pub use yuyib_bsp as bsp;
#[cfg(feature = "source1")]
pub use yuyib_source1 as source1;
#[cfg(feature = "source1")]
pub use yuyib_source1_assets as source1_assets;
#[cfg(feature = "source1")]
pub use yuyib_source1_bsp as source1_bsp;
#[cfg(feature = "source1")]
pub use yuyib_source1_scene as source1_scene;
#[cfg(feature = "source1")]
pub use yuyib_source1_render_3d as source1_render_3d;
#[cfg(feature = "tasks")]
pub use yuyib_tasks as tasks;
#[cfg(feature = "ui")]
pub use yuyib_ui as ui;
#[cfg(feature = "ui")]
pub use yuyib_ui_render as ui_render;
#[cfg(feature = "ui")]
pub use yuyib_ui_text as ui_text;
#[cfg(feature = "ui")]
pub use yuyib_ui_text_render as ui_text_render;
#[cfg(feature = "source1")]
pub use yuyib_vmf as vmf;
#[cfg(feature = "source1")]
pub use yuyib_vmf_model as vmf_model;
#[cfg(feature = "source1")]
pub use yuyib_vmt as vmt;
#[cfg(feature = "source1")]
pub use yuyib_vtf as vtf;
#[cfg(feature = "webview")]
pub use yuyib_webview as webview;

#[cfg(all(feature = "app", any(feature = "two-d-runtime", feature = "three-d")))]
pub mod views;

/// Imports that are useful in nearly every Yuyib application.
pub mod prelude {
    #[cfg(feature = "app")]
    pub use crate::app::{
        Application, FrameContext, RedrawTimer, RenderLoop, ViewError, ViewHandle, ViewLayer,
        ViewLayers, ViewLayout, ViewRect, WindowEventContext,
    };
    #[cfg(all(feature = "app", feature = "two-d-runtime"))]
    pub use crate::views::SceneView2d;
    #[cfg(all(feature = "app", feature = "three-d"))]
    pub use crate::views::SceneView3d;
    #[cfg(feature = "ui")]
    pub use crate::app::{
        ApplicationUi, ApplicationUiLayer, ComponentRefresh, NativeTextInput, NativeUiTextConfig,
        NativeUiTextError, NativeUiTextInitError, NativeUiTooltip, TextInputResponse, UiDrawList,
        UiPoll, UiVisualStyle, pause_overlay_tree,
    };
    #[cfg(all(windows, feature = "windows-accessibility"))]
    pub use crate::app::{NativeTextGroup, TextFieldState, WindowsTextAccess};
    #[cfg(feature = "webview")]
    pub use crate::app::{ApplicationWebView, ApplicationWebViewHandle};
    #[cfg(feature = "assets")]
    pub use crate::assets::{
        AssetId, AssetImporter, AssetLoadFailure, AssetLoadId, AssetLoadInfo, AssetLoadProgress,
        AssetLoadQueue, AssetLoadReporter, AssetLoadState, AssetLoadSubmitError, AssetLoadSummary,
        AssetLoadTakeError, AssetLoadUpdate, AssetLoader, AssetMetadata, AssetPublishError,
        AssetServer, AssetServerUpdate, AssetState, AssetUploadBudget, AssetUploadId,
        AssetUploadPriority, AssetUploadQueue, AssetUploadQueueConfig, AssetUploadResult,
        AssetUploadUpdate, Assets, ImportCancellation, ImportContext, ImportDependency,
        ImportDependencyKind, ImportDiagnostic, ImportDiagnosticSeverity, ImportError, ImportMatch,
        ImportProbe, ImportResult, ImportSource, ImporterDescriptor, ImporterIdentity,
        ImporterOutput, ImporterRegistrationError, ImporterRegistry, ImporterRegistryConfigError,
        ImporterRegistryLimits, OwnedImportSource, PreparedAsset,
    };
    #[cfg(feature = "audio")]
    pub use crate::audio::{AudioClip, AudioEngine, AudioLoadLimits};
    #[cfg(feature = "three-d")]
    pub use crate::character_3d::{
        CharacterCollisionError3d, CharacterCollisionResolution3d, CharacterController3d,
        CharacterControllerConfig3d, CharacterControllerEvent3d, CharacterInput3d,
        CharacterModelPlacement3d, CharacterModelPlacementError3d, CharacterMotor3d,
        CharacterMotorConfig3d, CharacterMotorEvent3d, CharacterMovingPlatform3d,
        CharacterSpawnAnchor3d, CharacterSpawnOptions3d, CharacterSpawnRejectCounts3d,
        CharacterSpawnRejectReason3d, CharacterSpawnReport3d, CharacterSpawnSelection3d,
        CharacterSpawnSurfaceSelection3d, step_character_motors_3d,
    };
    #[cfg(feature = "character-2d")]
    pub use crate::character_2d::{
        PlatformerController2d, PlatformerControllerConfig2d, PlatformerControllerError2d,
        PlatformerControllerEvent2d, PlatformerInput2d, PlatformerStep2d,
    };
    #[cfg(feature = "three-d")]
    pub use crate::profile_3d::{
        AnimatedCharacter3d, AnimatedCharacterError, AnimatedCharacterLoad3d,
        AnimatedCharacterStatus, CharacterGame3d, DynamicsOverlay3d, DynamicsOverlayError3d,
        EnvironmentPreset, EnvironmentPresetError, EnvironmentProbeSource, Game3dPlayableLoad,
        Game3dPlayableLoadError, Game3dPlayableLoadStatus, Game3dProfile, Game3dProfileConfig,
        Game3dProfileError, Game3dProfileStatus, OUTDOOR_PROBE_HDR, PlayableDrawStatus,
        PlayableLoop3d, PlayableLoopDesc3d, PlayableLoopError3d,
    };
    #[cfg(feature = "cooked-world")]
    pub use crate::profile_2d::{WorldFloor2d, WorldScene2d};
    #[cfg(feature = "two-d-runtime")]
    pub use crate::profile_2d::{
        CameraCut2d, CameraDirector2d, CameraFollow2d, CameraFollowRuntime2d, CameraShake2d,
        DaylightClock2d, DaylightCycle2d, DaylightError2d, DaylightKey2d, DaylightSample2d,
        FogFade2d, Game2dProfile, Game2dProfileError, LevelCell2d, LevelFlow2d, LevelFlowUpdate2d, LevelNav2d,
        LevelNavError2d, LocationFrame2d, LocationPortal2d, LocationPortalAction2d,
        LocationStack2d, LocationStackError2d, MapCamera2d, MapEdgeIndicator2d, PlayableLoop2d, PlayableLoopDesc2d,
        PlayableLoopError2d, TileRoute2d, TileRouteConfig2d, TileRouteError2d, TileRouteOutcome2d,
        TileRoutePlan2d, TileRoutePreview2d, TileRouteResumeError2d, TileRouteUpdate2d, WorldBounds2d,
        WorldBoundsError2d,
    };
    #[cfg(all(feature = "two-d-runtime", feature = "character-2d"))]
    pub use crate::profile_2d::{
        PlatformerPlayable2d, PlatformerPlayableDesc2d, PlatformerPlayableError2d,
        physics_to_sprite,
    };
    #[cfg(feature = "core")]
    pub use crate::core::{FrameEvents, FrameInfo, Runtime, RuntimeEvent};
    #[cfg(feature = "ecs")]
    pub use crate::ecs::prelude::*;
    #[cfg(feature = "game")]
    pub use crate::game::{
        FixedTime, FixedUpdateConfig, FixedUpdateConfigError, FixedUpdateStats, Game, GameFrame,
        GamePlugin, GameSchedule, GameTime,
    };
    #[cfg(feature = "two-d-runtime")]
    pub use crate::animation::{
        AnimationError, AnimationSet, AnimationStateDef, AnimationStateMachine, PlayOutcome,
    };
    #[cfg(feature = "two-d-runtime")]
    pub use crate::game_2d::{
        AnimatedSprite2d, DrawBudget2d, Game2dScene, Game2dSceneConfig, Game2dSceneError,
        Game2dSceneStats, KinematicSpriteController2d, KinematicSpriteControllerError2d,
        KinematicSpriteMove2d, SceneSnapshot2d, Sprite2d, SpriteAnimationEvent2d, SpriteAnimator2d,
        SpriteAnimatorError2d, SpriteExtractionLimits2d, SpriteFacing2d, SpriteMoveInput2d,
        SpriteViewport2d, TextureCacheConfig2d, TextureQueueError2d, TileAnimFrame2d, TileCollision2d,
        TileFog2d, TileFogError2d, TileFogLimits2d, TileFogSaveError2d, TileFogStats2d,
        TileVisibility2d, TileVision2d,
        TileNavGrid2d, TileNavOutcome2d, TileNavStats2d, TileRegionAnimation2d,
        TileKinematicAabbContact2d, TileKinematicAabbLimits2d, TileKinematicAabbMove2d, TileMap2d,
        TileMapComposer2d, TileMapComposerError2d, TileStamp2d, TileViewport2d, TileFlip2d,
        VelocityFacingPolicy2d, VelocityFacingPose2d, apply_cardinal_clips_2d,
        apply_velocity_facing_2d, build_tile_static_colliders_2d, extract_tile_collisions_2d,
        extract_tiles_2d, extract_tiles_chunked_2d, extract_visible_sprites_2d,
        resolve_cardinal_clips_2d, resolve_kinematic_tilemap_aabb_2d, resolve_velocity_facing_2d,
        step_kinematic_sprite_controller_2d, step_sprite_animations_2d, step_sprite_animators_2d,
        step_tile_map_animations_2d, step_vector_particles_2d, Cardinal2d, CardinalClipPolicy2d,
        Decal2d, ExtractedVectorShapes2d, Layer2d, Particle2d, ParticleEmitter2d, VectorShape2d,
        extract_vector_shapes_2d,
    };
    #[cfg(feature = "two-d-runtime")]
    pub use crate::render_2d::{
        GpuVectorMesh2d, LightCone2d, LightRenderer2d, Lighting2d, LightingBudget2d,
        LightingError2d, LightingSnapshot2d, LightingStats2d, PointLight2d, RetainedVectorScene2d,
        ShadowQuery2d, ShadowRect2d, VectorBlendMode2d, VectorClipRect2d,
        VectorAabb2d, VectorDraw2d, VectorDrawStats2d, VectorFill2d, VectorGradientStop2d,
        VectorMesh2d, VectorMeshError2d, VectorMeshId2d, VectorPath2d, VectorPathCommand2d,
        VectorPathError2d, VectorRenderBudget2d, VectorRenderer2d, VectorSceneError2d,
        VectorVertex2d,
    };
    #[cfg(feature = "three-d")]
    pub use crate::game_3d::{
        CollisionFlags3d, DirectionalLight3d, LocalMatrixTransform3d, LocalTransform3d, LodGroup3d,
        LodLevel3d, Model3d, Parent3d, RenderFlags3d, SceneBounds3d, SceneBoundsError3d,
        SceneBoundsResult3d, SceneCollisionBuildLimits3d, SceneCollisionError3d,
        SceneCollisionLimitResource3d, StaticSceneCollider3d, StaticSceneCollisionDraw3d,
        StaticSceneCollisionPrimitive3d, Transform3d, WorldTransform3d,
        build_static_scene_collider_3d, build_static_scene_collider_3d_from_draws_with,
        extract_models, extract_models_for_static_collision, extract_models_with_lod_3d,
        scene_bounds_3d,
    };
    #[cfg(feature = "gameplay")]
    pub use crate::gameplay::interaction_2d::{
        InteractionLayer2d, PointerInteraction2dConfig, request_pointer_interaction_2d,
    };
    #[cfg(feature = "gameplay")]
    pub use crate::gameplay::interaction_3d::{UseRaycast3dConfig, request_use_raycast_3d};
    #[cfg(feature = "gameplay")]
    pub use crate::gameplay::{
        ActionId, ActionStates, ActionValue, DialogueChoice, DialogueChoiceId, DialogueCondition,
        DialogueEffect, DialogueEvent, DialogueGraph, DialogueId, DialogueNode, DialogueNodeId,
        DialoguePresentation, DialogueSession, Interactable, InteractionCursorHint,
        InteractionPrompt2d, InteractionRequested, ObjectiveId, QuestBook, QuestDefinition,
        QuestEventId, QuestId, QuestObjective, QuestSignal, QuestStatus, StoryFlagId, StoryFlags,
        Trigger, WorldInteractionActivation, WorldInteractionEvent, WorldInteractionEvents,
        WorldInteractionState, WorldInteractionTarget,
    };
    #[cfg(feature = "three-d")]
    pub use crate::gltf::{
        AnimationClipIndex, AnimationPlayState, AnimationPlayer, GltfAssetImporter, ImportLimits,
        ImportOptions, ImportPolicy, ImportReport, ImportedAsset, ImportedScene, SkippedPrimitive,
        cook_key_for_gltf_source, decode_imported_asset, encode_imported_asset,
        gltf_imported_cooker_identity, import_options_fingerprint, import_path,
        import_path_with_options, import_scene_bytes_cached, import_scene_bytes_cached_at,
        import_scene_bytes_embedded, import_scene_path, import_scene_path_with_options,
        sample_animation, GLTF_IMPORTED_COOKER_ID, GLTF_IMPORTED_COOK_SCHEMA,
    };
    #[cfg(any(feature = "two-d-runtime", feature = "three-d"))]
    pub use crate::image::{
        DecodePolicy, DecodedImage, ImageEncodeError, ImageFormat, ImageFormatPolicy,
        Rgba8ReferenceMetrics, compress_rgba8_luminance, encode_png_rgba8, reference_metrics_rgba8,
        rgba8_luminance, write_png_rgba8,
    };
    #[cfg(any(feature = "ui", feature = "three-d", feature = "gamepad-2d"))]
    pub use crate::input::GamepadNavigation2d;
    #[cfg(feature = "three-d")]
    pub use crate::input::{
        CharacterCameraMode3d, CharacterFollowCamera3d, CharacterFollowCameraError3d,
        CollisionAwareThirdPersonCamera3d, FreeCameraAction3d, FreeCameraBindings3d,
        FreeCameraConfig3d, FreeCameraController3d, FreeCameraError3d, FreeCameraEvent3d,
        KeyboardActionMap, MAX_THIRD_PERSON_CAMERA_COLLISION_ITERATIONS,
        MAX_THIRD_PERSON_CAMERA_PROBE_STEPS, PlayerCharacterBindings3d,
        PlayerCharacterControlConfig3d, PlayerCharacterControlError3d, PlayerCharacterControls3d,
        ThirdPersonCameraConfig3d, ThirdPersonCameraError3d, ThirdPersonCameraUpdate3d,
        ThirdPersonOrbit3d, WinitKeyboardAdapter, player_actions,
    };
    #[cfg(feature = "gamepad-2d")]
    pub use crate::input::{
        GamepadButton, GilrsGamepadAdapter2d, GilrsGamepadError2d, VirtualStick2d,
    };
    #[cfg(any(feature = "ui", feature = "three-d"))]
    pub use crate::input::{UiDpiPolicy, WinitUiAdapter};
    #[cfg(feature = "three-d")]
    pub use crate::model::{
        Material, MaterialFactorPatch, Mesh, MeshPrimitive, MeshPrimitiveRef, MissingUvBinding,
        Model, ModelHandle, ModelMaterialPolicy, ModelMaterialPolicyError, ModelMaterialUsage,
        ModelMaterialUsageEntry, ModelTexture, ModelTextureSource, ModelTextureUsage,
        ModelTextureUsageEntry, SpecularGlossinessMaterial,
    };
    #[cfg(feature = "three-d")]
    pub use crate::model_assets::{
        ModelTextureBindings, ModelTextureLoader, ResolvedModelTextureSource,
    };
    #[cfg(feature = "net")]
    pub use crate::net::{
        FrameCodec, FrameLimits, JsonConnection, JsonLimits, ProtocolVersion, TcpServer, connect,
    };
    #[cfg(feature = "physics")]
    pub use crate::physics::{
        Aabb2d, Aabb3d, AabbCollider2d, AabbCollider3d, BodyId2d, BodyId3d, CharacterMoveConfig2d,
        CharacterMoveResult2d, Circle, CircleCollider, CollisionGroups2d, CollisionGroups3d,
        ContactPair2d, ContactPair3d, DynamicsBackend2d, DynamicsBackend3d, DynamicsBackendError2d,
        DynamicsBackendError3d, DynamicsFixedStepper2d, DynamicsFixedStepper3d,
        DynamicsWorldConfig2d, DynamicsWorldConfig3d, JointId2d, JointId3d, Position2d, Position3d,
        Ray2d, Ray3d, SphereCollider3d, SphereMeshResolution3d, StaticAabb2d,
        StaticAabbBroadphase2d, StaticAabbBroadphaseError2d, StaticAabbBroadphaseLimits2d,
        StaticRaycastAabbHit2d, TriangleMesh3d, TriangleMeshError, TriangleMeshQueryError,
        TriangleMeshRayHit3d, Vec2, DEFAULT_MIN_WALKABLE_NORMAL_Y,
        default_max_walkable_slope_radians, Vec3, Velocity2d, Velocity3d,
        resolve_kinematic_aabb_2d,
    };
    #[cfg(feature = "physics-rapier")]
    pub use crate::physics::RapierDynamicsWorld3d;
    #[cfg(feature = "physics-rapier2d")]
    pub use crate::physics::RapierDynamicsWorld2d;
    #[cfg(feature = "platform")]
    pub use crate::platform::{
        CursorControl, CursorControlOutcome, CursorGrab, Window, WindowConfig, WindowMode,
    };
    #[cfg(feature = "render")]
    pub use crate::render::{
        CapturedFrameRgba8, ClearColor, ColorPostProcess, ColorPostProcessError, BloomConfig,
        ColorGradeConfig, FxaaConfig, FxaaQuality, GraphPassDescriptor, MAX_OFFSCREEN_DIMENSION,
        OFFSCREEN_COLOR_FORMAT, OffscreenRenderer, OffscreenRendererInitError, RenderGraph,
        RenderGraphBuildError, RenderPassId, RenderPhase, RenderResourceId, RenderStatus,
        RenderViewport, RenderViewportError, Renderer, RendererOptions, RendererState, SurfaceColorFormat,
        TEXTURE_READBACK_BYTES_PER_ROW_ALIGNMENT, TextureReadbackError, TextureReadbackFormat,
        ToneMapping, padded_bytes_per_row, read_texture_rgba8,
    };
    #[cfg(feature = "three-d")]
    pub use crate::render_3d::{
        BaseColorSceneRenderer3d, Camera3d, Game3dLighting, Game3dScene, Game3dSceneConfig,
        Game3dSceneError, Game3dSceneStats, Game3dShading, SceneSnapshot3d, GltfSceneColliderLayer3d,
        GltfSceneColliderLayerId3d, GltfSceneCollisionConfig3d, GltfSceneCollisionConfigError3d,
        GltfSceneCollisionLimits3d, GltfSceneCollisionMatchMode3d, GltfSceneCollisionNameMatch3d,
        GltfSceneCollisionPredicate3d, GltfSceneCollisionSelector3d, GltfSceneGpuProgress,
        GltfSceneLoad, GltfSceneLoadConfig, GltfSceneLoadError, GltfSceneLoadProgress,
        GltfSceneLoadStage, GltfSceneLoadStartError, GpuPbrMesh, LambertLighting3d, LitMaterial3d,
        LitMeshRenderer3d, LitSceneRenderer3d, LoadedGltfScene, LoadedGltfSceneMaterialPolicyError,
        LoadedGltfSceneRenderError, MAX_SKIN_JOINTS, MeshInstance3d, MeshRenderer3d,
        MeshTransform3d, ModelUploadBudget3d, ModelUploadProgress3d, PbrAlphaCutoff3d,
        PbrAlphaMode3d, PbrLighting3d, PbrMaterial3d, PbrMeshRenderer3d, PbrSceneRenderError,
        PreparedSpecularIbl3d, PreparedEquirectEnvironment3d, PreparedSkybox3d, GgxCookConfig, cook_ggx_specular_ibl, GpuSpecularIbl3d, GpuSkybox3d, SkyboxRenderer3d, DirectionalShadowCaster3d, DirectionalShadowConfig, DirectionalShadowPolicy, FactorShadowCasterDraw, GpuDirectionalShadow, TexturedShadowCasterDraw, shadow_coverage_contains, shadow_texel_world_size, SsaoPolicy, SsaoPolicyError, DiffuseIrradianceSh3d, DepthLoad, SceneRenderer3d,
        SkeletalSceneRenderer3d, SkeletalTextureResources, SkinnedMeshRenderer3d,
        StandardMaterial3d, StandardRenderer3d, TexturedLitMaterial3d, TexturedLitMeshRenderer3d,
        TexturedMaterial3d, TexturedMeshRenderer3d, TexturedSkeletalSceneRenderer3d,
        TexturedSkinnedMaterial3d, TexturedSkinnedMeshRenderer3d, UnboundMaterialPolicy3d,
        ViewportRay3d,
    };
    #[cfg(feature = "two-d-runtime")]
    pub use crate::render_texture::{
        AnisotropyFallback, PreparedTextureUpload, TextureCache, TextureMipmapPolicy,
        TextureSampler, TextureSamplingDiagnostics, TextureSamplingPreset,
    };
    #[cfg(feature = "three-d")]
    pub use crate::scene::{SceneSelection, SpawnedScene, spawn_scene};
    #[cfg(feature = "source1")]
    pub use crate::source1::{
        LoadedSource1Model, Source1ModelImportError, Source1ModelImportOptions,
        Source1ModelImportReport, Source1ModelLoader, Source1ModelMaterialPolicy,
    };
    #[cfg(feature = "source1")]
    pub use crate::source1_bsp::{
        LoadedSource1Bsp, Source1BspImportError, Source1BspImportOptions,
        Source1BspImportReport, Source1BspLoader, Source1BspMaterialDiagnostic,
        source_position_to_yuyib, source_vector_to_yuyib,
    };
    #[cfg(feature = "three-d")]
    pub use crate::shader::{ShaderProgram, ShaderPrototype, ShaderSource};
    #[cfg(feature = "tasks")]
    pub use crate::tasks::{TaskPool, TaskPoolConfig};
    #[cfg(feature = "two-d-runtime")]
    pub use crate::two_d::{
        ImportedSpriteAnimation, ImportedSpriteAnimationFrame, ImportedSpriteAtlas,
        ImportedSpriteRegion, RuntimeSpriteAtlas, SpriteAnimation, SpriteAnimationState,
        SpriteAtlasBindError, SpriteAtlasImportError, SpriteAtlasImportLimits,
        SpriteAtlasImportLimitsError, SpriteAtlasImporter, SpriteSheet, Texture, TextureHandle,
        TextureRegion, register_sprite_atlas_importer,
    };
    #[cfg(feature = "two-d-runtime")]
    pub use crate::tiled::{
        BoundTiledMap2d, ImportedTiledMap, ImportedTiledObject2d, ImportedTiledObjectLayer2d,
        ImportedTiledTileset2d, ImportedTiledVisualLayer2d, TiledAssembleError, TiledBindError,
        TiledPropertyValue, world_from_tiled_px,
    };
    #[cfg(feature = "two-d")]
    pub use crate::tiled::{
        ExternalLdtkLevelBytes, ExternalTilesetBytes, LDTK_PROJECT_MEDIA_TYPE, LdtkProjectImporter,
        TILED_MAP_MEDIA_TYPE, TILED_MAP_XML_MEDIA_TYPE, TiledImportError, TiledImportLimits,
        TiledImportLimitsError, TiledMapImporter, register_ldtk_project_importer,
        register_tiled_map_importer,
    };
    #[cfg(feature = "ui")]
    pub use crate::ui::{
        CaptionAlign, CaptionStyle, KeyboardInput, LayoutWithMeasureError, UiAction, UiBuilder,
        UiInputState, UiMeasurer, UiSliderRange, UiTokens, layout_with_measurer,
    };
    #[cfg(feature = "ui")]
    pub use crate::ui::components::{
        Minimap, MinimapAction, MinimapProjection, Slider, SliderAction, SliderProjection,
        SliderWheel, Tooltip,
        TooltipPlacement,
    };
    #[cfg(feature = "ui")]
    pub use crate::ui_render::UiSliderStyle;
    #[cfg(feature = "ui")]
    pub use crate::ui_text::{FontSource, TextEngine, TextLayoutOptions, TextLimits};
    #[cfg(feature = "ui")]
    pub use crate::ui_text_render::{
        GlyphAtlasConfig, TextColor, TextGlyphDrawOptions, TextGlyphRenderer, TextRasterizer,
        TextViewport,
    };
    #[cfg(feature = "webview")]
    pub use crate::webview::{BinaryPayload, PageEvent, PageSessionId};
}
