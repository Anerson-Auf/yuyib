//! Проверки публичного API на устройстве. Запускать с `--ignored`.

use yuyib_2d::{Texture, TextureColorSpace, TextureSize};
use yuyib_assets::Assets;
use yuyib_render::{ClearColor, OffscreenRenderer, wgpu};
use yuyib_render_texture::{
    AnisotropyFallback, PreparedTextureArrayUpload, PreparedTextureUpload, TextureArrayLimits,
    TextureCache, TextureCacheUpdate, TextureMipmapPolicy, TextureSampler, TextureSamplingPreset,
    TextureUploadError, TextureUploader,
};

fn uploader(host: &mut OffscreenRenderer, capacity: usize) -> TextureUploader {
    let mut created = None;
    host.render_frame(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
        created = Some(TextureUploader::for_frame(frame, capacity));
    });
    created.unwrap()
}

fn prepare(width: u32, layers: u32, sampler: TextureSampler) -> PreparedTextureArrayUpload {
    let tile = Texture::new(TextureSize::new(width, 1).unwrap());
    let bytes = vec![255; width as usize * 4];
    PreparedTextureArrayUpload::rgba8(
        &vec![(&tile, bytes.as_slice()); layers as usize],
        sampler,
        TextureArrayLimits {
            max_dimension: width,
            max_layers: layers,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
#[ignore = "requires DX12 or Vulkan"]
fn shares_effective_descriptors_across_d2_and_arrays_and_respects_capacity() {
    let mut host = OffscreenRenderer::new(1, 1).unwrap();
    let mut uploads = uploader(&mut host, 3);
    let linear = TextureSampler::default().with_anisotropy_clamp(1);
    let tiles = uploads.upload_array(&prepare(4, 3, linear)).unwrap();
    let image =
        Texture::new(TextureSize::new(4, 2).unwrap()).with_color_space(TextureColorSpace::Linear);
    let single =
        PreparedTextureUpload::rgba8(&image, &[127; 32], linear.with_anisotropy_clamp(0)).unwrap();
    let d2 = uploads.upload(&single).unwrap();
    assert_eq!(tiles.sampler(), d2.sampler());
    assert_eq!(tiles.sampler_settings(), linear);
    assert_eq!(tiles.format(), wgpu::TextureFormat::Rgba8UnormSrgb);
    assert_eq!(d2.format(), wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(
        d2.sampling_diagnostics().anisotropy_fallback(),
        Some(AnisotropyFallback::RaisedToMinimum)
    );
    assert_eq!(tiles.sampling_diagnostics().anisotropy_fallback(), None);
    assert_eq!(tiles.view().texture().depth_or_array_layers(), 3);
    assert_eq!(tiles.view().texture().mip_level_count(), 3);
    assert_eq!(uploads.cached_sampler_count(), 1);

    let one = uploads.upload_array(&prepare(1, 1, linear)).unwrap();
    let disabled = uploads
        .upload_array(&prepare(
            4,
            2,
            linear.with_mipmaps(TextureMipmapPolicy::Disabled),
        ))
        .unwrap();
    assert_eq!(one.sampler(), disabled.sampler());
    assert_ne!(one.sampler(), tiles.sampler());
    let repeat = TextureSampler {
        address_mode_u: wgpu::AddressMode::Repeat,
        ..linear
    };
    assert_ne!(
        uploads
            .upload_array(&prepare(4, 3, repeat))
            .unwrap()
            .sampler(),
        tiles.sampler()
    );
    assert_eq!(uploads.cached_sampler_count(), 3);
    let pixel = prepare(4, 2, TextureSamplingPreset::PixelArt.sampler());
    let a = uploads.upload_array(&pixel).unwrap();
    let b = uploads.upload_array(&pixel).unwrap();
    assert_ne!(a.sampler(), b.sampler());
    assert_ne!(a.sampler(), disabled.sampler());
    assert_eq!(uploads.cached_sampler_count(), 3);
    assert_eq!(uploads.upload(&single).unwrap().sampler(), tiles.sampler());
    uploads.clear_samplers();
    assert_eq!(uploads.cached_sampler_count(), 0);
    assert_ne!(uploads.upload(&single).unwrap().sampler(), tiles.sampler());

    let mut uncached = uploader(&mut host, 0);
    let a = uncached.upload_array(&pixel).unwrap();
    assert_ne!(
        a.sampler(),
        uncached.upload_array(&pixel).unwrap().sampler()
    );
    assert_eq!(uncached.cached_sampler_count(), 0);
}

#[test]
#[ignore = "requires DX12 or Vulkan"]
fn texture_cache_preserves_a_d2_binding_after_replacement_and_failed_upload() {
    let mut host = OffscreenRenderer::new(1, 1).unwrap();
    let image = Texture::new(TextureSize::new(4, 2).unwrap());
    let linear = TextureSampler::default().with_anisotropy_clamp(1);
    let single = PreparedTextureUpload::rgba8(&image, &[127; 32], linear).unwrap();
    let mut cache = TextureCache::new();
    let mut assets = Assets::new();
    let id = assets.insert(image.clone());
    host.render_frame(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
        assert_eq!(
            cache.upsert_prepared_for_frame(frame, id, &single),
            Ok(TextureCacheUpdate::Inserted)
        );
        assert_eq!(
            cache.upsert_rgba8_for_frame(frame, id, &image, &[120; 32], linear),
            Ok(TextureCacheUpdate::Replaced)
        );
        let previous = cache.get(id).unwrap().view().clone();
        let border = TextureSampler {
            address_mode_u: wgpu::AddressMode::ClampToBorder,
            ..linear
        };
        assert_eq!(
            cache.upsert_rgba8_for_frame(frame, id, &image, &[100; 32], border),
            Err(TextureUploadError::ClampToBorderUnsupported)
        );
        let gpu = cache.get(id).unwrap();
        assert_eq!(gpu.view(), &previous);
        assert_eq!(gpu.metadata(), &image);
        assert_eq!(gpu.view().texture().depth_or_array_layers(), 1);
        assert_eq!(gpu.sampling_diagnostics().mip_level_count(), 3);
        // У D2 и однослойного D2Array одинаковый extent. Размерность проверяет WGPU.
        let layout = frame
            .device()
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ordinary D2 texture"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let _binding = frame
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ordinary D2 material binding"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(gpu.view()),
                }],
            });
    });
}

#[test]
#[ignore = "requires DX12 or Vulkan"]
fn device_limits_and_unsupported_sampler_fail_before_cache_or_queue_changes() {
    let mut host = OffscreenRenderer::new(1, 1).unwrap();
    let limits = host.with_raw_gpu(|device, _| device.limits());
    let mut uploads = uploader(&mut host, 4);
    let max_layers = limits.max_texture_array_layers;
    let max_size = limits.max_texture_dimension_2d;
    let nearest = TextureSamplingPreset::PixelArt.sampler();
    assert_eq!(
        uploads
            .upload_array(&prepare(1, max_layers + 1, nearest))
            .err(),
        Some(TextureUploadError::ArrayLayersUnsupported {
            layers: max_layers + 1,
            maximum: max_layers
        })
    );
    assert_eq!(
        uploads
            .upload_array(&prepare(max_size + 1, 1, nearest))
            .err(),
        Some(TextureUploadError::DimensionUnsupported {
            width: max_size + 1,
            height: 1,
            maximum: max_size
        })
    );
    let border = TextureSampler {
        address_mode_w: wgpu::AddressMode::ClampToBorder,
        ..nearest
    };
    assert_eq!(
        uploads.upload_array(&prepare(1, 1, border)).err(),
        Some(TextureUploadError::ClampToBorderUnsupported)
    );
    assert_eq!(uploads.cached_sampler_count(), 0);
    let valid = uploads
        .upload_array(&prepare(1, max_layers, nearest))
        .unwrap();
    assert_eq!(valid.layer_count(), max_layers);
    assert_eq!(uploads.cached_sampler_count(), 1);
    host.with_raw_gpu(|_, queue| queue.submit([]));
}

#[test]
#[ignore = "requires two DX12 or Vulkan devices"]
fn independent_renderers_do_not_share_entries_after_moving_the_host() {
    let mut first = OffscreenRenderer::new(1, 1).unwrap();
    let mut second = OffscreenRenderer::new(1, 1).unwrap();
    let mut a = uploader(&mut first, 1);
    let mut b = uploader(&mut second, 1);
    let tiles = prepare(7, 3, TextureSampler::default());
    let original = a.upload_array(&tiles).unwrap();
    std::mem::swap(&mut first, &mut second);
    assert_eq!(b.cached_sampler_count(), 0);
    b.upload_array(&tiles).unwrap();
    b.clear_samplers();
    assert_eq!(a.cached_sampler_count(), 1);
    assert_eq!(
        a.upload_array(&tiles).unwrap().sampler(),
        original.sampler()
    );
    for host in [&first, &second] {
        host.with_raw_gpu(|_, queue| queue.submit([]));
    }
}
