use super::*;

#[test]
fn identity_has_a_portable_red_fastest_layout() {
    let table = CookedColorLut::identity(2).unwrap();
    let bytes = table.as_bytes();
    assert_eq!(table.edge(), 2);
    assert_eq!(bytes.len(), 16 + 8 * 8);
    assert_eq!(&bytes[..12], b"YLUT\x01\0\x01\x01\x02\0\0\0");
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    for (index, texel) in bytes[HEADER..].as_chunks::<TEXEL>().0.iter().enumerate() {
        for channel in 0..4 {
            let expected = if channel == 3 || index & (1 << channel) != 0 {
                ONE
            } else {
                0
            };
            assert_eq!(texel[channel * 2..channel * 2 + 2], expected.to_le_bytes());
        }
    }
    assert_eq!(CookedColorLut::from_bytes(bytes).unwrap(), table);
}

#[test]
fn unit_binary16_rounds_even_at_every_boundary() {
    fn decode(bits: u16) -> f32 {
        let exponent = i32::from(bits >> 10);
        let fraction = f32::from(bits & 1023);
        if exponent == 0 {
            fraction * 2.0_f32.powi(-24)
        } else {
            (1.0 + fraction / 1024.0) * 2.0_f32.powi(exponent - 15)
        }
    }
    assert_eq!(unit_half(-0.0), 0);
    for bits in 0..ONE {
        assert_eq!(unit_half(decode(bits)), bits);
        let mid = decode(bits).midpoint(decode(bits + 1));
        assert_eq!(unit_half(mid.next_down()), bits);
        assert_eq!(unit_half(mid), bits + (bits & 1));
        assert_eq!(unit_half(mid.next_up()), bits + 1);
    }
    assert_eq!(unit_half(1.0), ONE);
}

#[test]
fn baking_is_bounded_and_fails_at_the_first_invalid_channel() {
    for n in [0, 1, 65, u32::MAX] {
        assert_eq!(
            CookedColorLut::bake(n, |_| unreachable!()),
            Err(ColorLutError::InvalidEdge(n))
        );
    }
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.01, 1.01] {
        assert_eq!(
            CookedColorLut::bake(3, |[r, g, b]| if g > 0.0 {
                [r, value, b]
            } else {
                [r, g, b]
            }),
            Err(ColorLutError::InvalidSample {
                index: 3,
                channel: 1
            })
        );
    }
    let table = CookedColorLut::identity(MAX_COLOR_LUT_EDGE).unwrap();
    assert_eq!(table.as_bytes().len(), MAX_COLOR_LUT_BYTES);
    assert_eq!(MAX_COLOR_LUT_BYTES, 2_097_168);
    assert_eq!(CookedColorLut::from_bytes(table.as_bytes()).unwrap(), table);
}

#[test]
fn parsing_rejects_bad_headers_lengths_and_corruption() {
    use ColorLutError::{
        BadMagic, ChecksumMismatch, InvalidEdge, InvalidLength, TruncatedHeader,
        UnsupportedEncoding, UnsupportedVersion,
    };

    let table = CookedColorLut::identity(2).unwrap();
    let bytes = table.as_bytes();
    for length in 0..bytes.len() {
        let expected = if length < HEADER {
            TruncatedHeader
        } else {
            InvalidLength {
                expected: bytes.len(),
                actual: length,
            }
        };
        assert_eq!(CookedColorLut::from_bytes(&bytes[..length]), Err(expected));
    }
    let mut extra = bytes.to_vec();
    extra.push(0);
    assert_eq!(
        CookedColorLut::from_bytes(&extra),
        Err(InvalidLength {
            expected: bytes.len(),
            actual: bytes.len() + 1
        })
    );
    for (i, error) in [
        (0, BadMagic),
        (4, UnsupportedVersion(0)),
        (
            6,
            UnsupportedEncoding {
                domain: 0,
                format: 1,
            },
        ),
        (
            7,
            UnsupportedEncoding {
                domain: 1,
                format: 0,
            },
        ),
        (8, InvalidEdge(0)),
        (12, ChecksumMismatch),
        (HEADER, ChecksumMismatch),
        (bytes.len() - 1, ChecksumMismatch),
    ] {
        let mut bad = bytes.to_vec();
        bad[i] = 0;
        if bytes[i] == 0 {
            bad[i] = 1;
        }
        assert_eq!(CookedColorLut::from_bytes(&bad), Err(error));
    }
}

#[test]
fn valid_checksum_cannot_hide_bad_samples_or_padding() {
    let table = CookedColorLut::identity(2).unwrap();
    for (channel, bits) in [
        (0, 0x7e00_u16),
        (1, 0x7c00),
        (2, 0x8000),
        (0, ONE + 1),
        (3, 0),
    ] {
        let mut bytes = table.as_bytes().to_vec();
        let first = HEADER + 7 * TEXEL + channel * 2;
        bytes[first..first + 2].copy_from_slice(&bits.to_le_bytes());
        let crc = crc32(&bytes[HEADER..]);
        bytes[12..HEADER].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            CookedColorLut::from_bytes(&bytes),
            Err(ColorLutError::InvalidSample { index: 7, channel })
        );
    }
}

#[test]
fn all_three_dimensions_must_fit_the_device_before_upload() {
    assert_eq!(
        gpu::texture_extent(33, 32),
        Err(ColorLutError::DeviceLimit {
            edge: 33,
            limit: 32
        })
    );
    let size = gpu::texture_extent(32, 32).unwrap();
    assert_eq!(
        [size.width, size.height, size.depth_or_array_layers],
        [32; 3]
    );
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn surface_srgb_encoding_follows_the_linear_lut() -> Result<(), Box<dyn Error>> {
    use crate::{
        ColorPostProcess, FxaaConfig, GpuTimingMode, OffscreenBackend, OffscreenRenderer,
        TextureReadbackFormat, ToneMapping, post_process::PostProcessState, read_texture_rgba8,
    };

    let cooked = CookedColorLut::bake(2, |[r, g, b]| [r * g * b, (1.0 - r) * b, g])?;
    for backend in [OffscreenBackend::Dx12, OffscreenBackend::Vulkan] {
        let renderer = pollster::block_on(OffscreenRenderer::new_async_with_backend(
            7,
            5,
            GpuTimingMode::Disabled,
            backend,
        ))?;
        let lut = renderer.upload_color_lut(&cooked)?;
        let (device, queue) = renderer.with_raw_gpu(|d, q| (d.clone(), q.clone()));
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sRGB resolve readback"),
            size: wgpu::Extent3d {
                width: 7,
                height: 5,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut state = PostProcessState::default();
        let policy =
            ColorPostProcess::new(0.0, ToneMapping::LinearClamp)?.with_alpha_preservation(true);
        for config in [policy, policy.with_fxaa(FxaaConfig::street_city())] {
            state.configure(Some(config));
            for (selection, expected) in [
                (None, [137, 188, 225, 64]),
                (Some(&lut), [86, 198, 188, 64]),
            ] {
                state.set_lut(lut.device_id(), selection)?;
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                let (scene, _) = state.prepare(&device, [7, 5], format, &view);
                let input = wgpu::Color {
                    r: 0.25,
                    g: 0.5,
                    b: 0.75,
                    a: 0.25,
                };
                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sRGB resolve source"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(input),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                state.resolve(&mut encoder, &device, &queue, &view);
                queue.submit([encoder.finish()]);
                let pixels = read_texture_rgba8(
                    &device,
                    &queue,
                    &target,
                    7,
                    5,
                    TextureReadbackFormat::Bgra8,
                )?;
                for p in pixels.as_chunks::<4>().0 {
                    assert!(
                        p.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1),
                        "{p:?} vs {expected:?}"
                    );
                }
            }
        }
    }
    Ok(())
}
