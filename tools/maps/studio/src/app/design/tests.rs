use super::*;
use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use yuyib_render::{OffscreenRenderer, TextureReadbackFormat, read_texture_rgba8, wgpu};

struct View {
    ctx: Context,
    app: Workbench,
    size: [u32; 2],
    time: f64,
}

impl View {
    fn new(size: [u32; 2]) -> Self {
        let ctx = Context::default();
        set_style(&ctx);
        let app = Workbench::new(&ctx);
        Self {
            ctx,
            app,
            size,
            time: 0.,
        }
    }
    fn draw(&mut self, events: Vec<Event>) {
        self.output(events).textures_delta.clear();
    }
    fn output(&mut self, events: Vec<Event>) -> FullOutput {
        self.time += 0.018;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(self.size[0] as f32, self.size[1] as f32),
            )),
            time: Some(self.time),
            events,
            focused: true,
            ..Default::default()
        };
        self.ctx.run_ui(input, |ui| {
            self.app.draw(ui);
        })
    }
    fn key(&mut self, key: Key, mods: Modifiers) {
        for pressed in [true, false] {
            self.draw(vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: mods,
            }]);
        }
    }
    fn click(&mut self, pos: Pos2) {
        for pressed in [true, false] {
            self.draw(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }
}

#[test]
fn keyboard_preserves_both_edit_histories_and_close_guard() {
    let mut v = View::new([1000, 650]);
    v.draw(vec![]);
    v.draw(vec![]);
    let count = v.app.layout.doc.value.items.len();
    v.key(Key::D, Modifiers::COMMAND);
    assert_eq!(v.app.layout.doc.value.items.len(), count + 1);
    v.key(Key::Z, Modifiers::COMMAND);
    assert!(!v.app.dirty(Page::Ui));
    v.key(Key::Y, Modifiers::COMMAND);
    assert!(v.app.dirty(Page::Ui));
    v.click(pos2(316., 28.));
    assert!(v.app.page == Page::Motion);
    v.key(Key::Delete, Modifiers::NONE);
    assert_eq!(v.app.motion.doc.value.clips[0].frames.len(), 11);
    assert!(v.app.dirty(Page::Ui) && v.app.dirty(Page::Motion));
    v.app.request(&v.ctx, Intent::Leave(Exit::Quit));
    v.draw(vec![]);
    assert!(v.app.exit.is_none() && v.app.pending.is_some());
    v.key(Key::Escape, Modifiers::NONE);
    assert!(v.app.pending.is_none());
    v.key(Key::Z, Modifiers::COMMAND);
    assert!(v.app.dirty(Page::Ui) && !v.app.dirty(Page::Motion));
}

#[test]
fn drag_including_release_moves_once_and_undo_restores_the_original() {
    let mut v = View::new([1000, 650]);
    v.draw(vec![]);
    v.draw(vec![]);
    let original = v.app.layout.doc.value.clone();
    let start = pos2(617., 474.);
    let end = start - vec2(55., 44.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    v.draw(vec![Event::PointerMoved(start), button(start, true)]);
    v.draw(vec![Event::PointerMoved(start - vec2(20., 12.))]);
    v.draw(vec![Event::PointerMoved(end), button(end, false)]);
    let moved = v.app.layout.doc.value.clone();
    let button = moved.items.last().unwrap();
    assert!(button.x < 300 && button.y < 240);
    v.key(Key::Z, Modifiers::COMMAND);
    assert!(original == v.app.layout.doc.value);
    assert!(!v.app.layout.doc.can_undo());
    v.key(Key::Y, Modifiers::COMMAND);
    assert!(moved == v.app.layout.doc.value);
}

#[test]
fn saving_during_rename_writes_the_visible_key_and_clip() {
    let mut v = View::new([1000, 650]);
    let dir = tempfile::tempdir().unwrap();
    let layout = dir.path().join("панель.yui");
    let motion = dir.path().join("ротор.ysprite");
    let ui = v.app.layout.doc.value.encode().unwrap();
    v.app.layout.doc.save(&layout, ui, None).unwrap();
    let asset = &v.app.motion.doc.value;
    let sheet = asset.sheet.clone();
    let bytes = asset.encode().unwrap();
    v.app
        .motion
        .doc
        .save(&motion, bytes, Some((&sheet.name, &sheet.png)))
        .unwrap();
    for (page, pos, label) in [
        (Page::Ui, pos2(868., 179.), "confirm"),
        (Page::Motion, pos2(865., 190.), "spin"),
    ] {
        v.app.select(page);
        v.draw(vec![]);
        v.draw(vec![]);
        v.click(pos);
        assert!(v.ctx.text_edit_focused());
        v.key(Key::A, Modifiers::COMMAND);
        v.draw(vec![Event::Text(label.into())]);
        v.key(Key::S, Modifiers::COMMAND);
        assert!(v.app.error.is_none(), "{:?}", v.app.error);
        assert!(!v.app.dirty(page));
    }
    let doc = Document::decode(&std::fs::read(layout).unwrap()).unwrap();
    assert_eq!(doc.items.last().unwrap().key, "confirm");
    let anim = Sprites::decode(&motion, &std::fs::read(&motion).unwrap()).unwrap();
    assert_eq!(anim.clips[0].name, "spin");
}

#[test]
fn preview_routes_keys_and_pointer_to_the_native_tree_only() {
    let mut v = View::new([1000, 650]);
    v.draw(vec![]);
    v.draw(vec![]);
    v.click(pos2(680., 82.));
    v.draw(vec![]);
    v.key(Key::Tab, Modifiers::NONE);
    v.key(Key::Space, Modifiers::NONE);
    assert_eq!(v.app.layout.preview_result(), Some("grid   Выкл"));
    v.key(Key::Tab, Modifiers::NONE);
    v.key(Key::Enter, Modifiers::NONE);
    assert_eq!(v.app.layout.preview_result(), Some("labels   Вкл"));
    v.click(pos2(613., 475.));
    assert!(v.app.layout.preview_result().unwrap().contains("apply"));
    assert!(!v.app.dirty(Page::Ui));
    assert!(v.app.page == Page::Ui && v.app.pending.is_none());
    v.key(Key::Escape, Modifiers::NONE);
    assert!(v.app.layout.preview_result().is_none());
}

#[test]
fn invalid_rename_cannot_silently_save_an_old_key() {
    let mut v = View::new([1000, 650]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.yui");
    let original = v.app.layout.doc.value.encode().unwrap();
    v.app
        .layout
        .doc
        .save(&path, original.clone(), None)
        .unwrap();
    v.draw(vec![]);
    v.draw(vec![]);
    v.click(pos2(878., 179.));
    v.key(Key::A, Modifiers::COMMAND);
    v.draw(vec![Event::Text("grid".into())]);
    v.key(Key::S, Modifiers::COMMAND);
    assert!(v.app.error.is_some());
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn sample_files_round_trip_through_the_editor_and_runtime_importers() {
    let temp = tempfile::tempdir().unwrap();
    let dir =
        std::env::var_os("YUYIB_FRAME_DIR").map_or_else(|| temp.path().to_owned(), PathBuf::from);
    let mut v = View::new([1000, 650]);
    let motion = dir.join("rotor.ysprite");
    let layout = dir.join("panel.yui");
    let ui = v.app.layout.doc.value.encode().unwrap();
    let asset = &v.app.motion.doc.value;
    let sheet = asset.sheet.clone();
    let bytes = asset.encode().unwrap();
    v.app.layout.doc.save(&layout, ui.clone(), None).unwrap();
    v.app
        .motion
        .doc
        .save(&motion, bytes.clone(), Some((&sheet.name, &sheet.png)))
        .unwrap();
    v.app.perform(&v.ctx, Intent::Open(layout)).unwrap();
    assert_eq!(v.app.layout.doc.value.encode().unwrap(), ui);
    v.app.perform(&v.ctx, Intent::Open(motion)).unwrap();
    assert_eq!(v.app.motion.doc.value.encode().unwrap(), bytes);
    assert!(!v.app.dirty(Page::Motion));
    v.app
        .perform(&v.ctx, Intent::Open(dir.join("rotor.png")))
        .unwrap();
    assert_eq!(v.app.motion.doc.value.regions.len(), 1);
    assert!(v.app.motion.doc.path().is_none());
}

#[test]
fn failed_open_keeps_edits_and_path() {
    let ctx = Context::default();
    let mut desk = Workbench::new(&ctx);
    desk.layout.doc.value.items[0].key = "edited".into();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.yui");
    std::fs::write(&path, b"{}").unwrap();
    assert!(desk.perform(&ctx, Intent::Open(path)).is_err());
    assert_eq!(desk.layout.doc.value.items[0].key, "edited");
    assert!(desk.layout.doc.path().is_none());
    assert!(desk.dirty(Page::Ui));
}

fn capture(
    ctx: &Context,
    size: [u32; 2],
    mut output: FullOutput,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> Vec<u8> {
    let [width, height] = size;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let mut renderer = Renderer::new(device, format, RendererOptions::default());
    let desc = ScreenDescriptor {
        size_in_pixels: size,
        pixels_per_point: output.pixels_per_point,
    };
    for (id, delta) in &output.textures_delta.set {
        for update in delta {
            renderer.update_texture(device, queue, *id, update);
        }
    }
    output.textures_delta.clear();
    let jobs = ctx.tessellate(output.shapes, desc.pixels_per_point);
    let mut encoder = device.create_command_encoder(&Default::default());
    let callbacks = renderer.update_buffers(device, queue, &mut encoder, &jobs, &desc);
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    renderer.render(&mut pass.forget_lifetime(), &jobs, &desc);
    queue.submit(callbacks.into_iter().chain([encoder.finish()]));
    read_texture_rgba8(
        device,
        queue,
        &texture,
        width,
        height,
        TextureReadbackFormat::Rgba8,
    )
    .unwrap()
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn map_layout_and_sprite_editors_draw_meaningful_frames_offscreen() {
    let gpu = OffscreenRenderer::new(8, 8).unwrap();
    for size in [[1000, 650], [1360, 864]] {
        let [w, h] = size;
        let mut frames = vec![];
        for (page, name) in [
            (Some(Page::Ui), "layout"),
            (Some(Page::Motion), "sprites"),
            (None, "map"),
            (None, "route"),
            (None, "world"),
            (None, "reach"),
            (None, "reachable"),
            (None, "closure"),
        ] {
            let ctx = Context::default();
            let mut studio = Studio::new(&ctx, None);
            if let Some(page) = page {
                studio.open_design(&ctx, None);
                studio.designer.as_mut().unwrap().select(page);
            } else if matches!(name, "world" | "reach" | "reachable" | "closure") {
                studio.open_levels(&ctx, Some(PathBuf::from("../examples/levels.yworld")));
                let desk = studio.levels.as_mut().unwrap();
                assert!(desk.error.is_none());
                match name {
                    "reach" => desk.inspect_upper_floor([3, 5]),
                    "reachable" => desk.inspect_upper_floor([13, 5]),
                    "closure" => desk.inspect_closure(),
                    _ => {}
                }
            } else if name == "route" {
                studio.ed.set_tool(crate::features::edits::Tool::Route);
                for x in [3, 22] {
                    studio.ed.begin(mapkit::Cell::new(x, 14), false).unwrap();
                }
            }
            let mut output = FullOutput::default();
            for frame in 0..4 {
                output.append(ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            vec2(w as f32, h as f32),
                        )),
                        time: Some(f64::from(frame) * 0.018),
                        focused: true,
                        ..Default::default()
                    },
                    |ui| studio.draw(ui),
                ));
            }
            let pixels =
                gpu.with_raw_gpu(|device, queue| capture(&ctx, size, output, device, queue));
            assert_eq!(pixels.len(), w as usize * h as usize * 4);
            let colors = pixels.as_chunks::<4>().0;
            if name == "closure" {
                let red = colors
                    .iter()
                    .enumerate()
                    .filter(|(index, p)| {
                        let x = *index as u32 % w;
                        x > 245
                            && x < w - 285
                            && p[0].abs_diff(209) <= 2
                            && p[1].abs_diff(54) <= 2
                            && p[2].abs_diff(53) <= 2
                    })
                    .count();
                assert!(red > 200, "missing barrier at {w} {red}");
            }
            if matches!(name, "reach" | "reachable" | "closure") {
                let mut island = 0;
                let mut hatches = 0;
                let mut near = 0;
                for (offset, &[r, g, b, _]) in colors.iter().enumerate() {
                    let x = offset as u32 % w;
                    let y = offset as u32 / w;
                    if x <= 245 || x >= w - 285 || y <= 115 || y >= h - 45 {
                        continue;
                    }
                    island += usize::from(
                        r.abs_diff(124) <= 2 && g.abs_diff(54) <= 2 && b.abs_diff(59) <= 2,
                    );
                    hatches += usize::from(r > 210 && g > 125 && b > 110 && b < 155 && g < 180);
                    near += usize::from(r < 45 && g > 110 && g <= 133 && b.abs_diff(109) <= 4);
                }
                assert!(near > 1000, "missing distance tint at {w} {name} {near}");
                if name != "reachable" {
                    assert!(
                        island > 8000 && hatches > 100,
                        "missing isolation at {w} {island} {hatches}"
                    );
                } else {
                    assert_eq!((island, hatches), (0, 0), "unexpected isolation at {w}");
                }
            }
            assert!(
                colors
                    .iter()
                    .filter(|p| p[0] > 210 && p[1] > 140 && p[2] < 125)
                    .count()
                    > 1100
            );
            if page.is_some() {
                assert!(
                    colors
                        .iter()
                        .filter(|p| p[1] > 145 && p[0] < 145 && p[2] > 125)
                        .count()
                        > 1000
                );
            } else {
                assert!(colors.iter().filter(|p| p[2] > 90 && p[0] < p[2]).count() > 3000);
            }
            if let Some(dir) = std::env::var_os("YUYIB_FRAME_DIR") {
                let path = PathBuf::from(dir).join(format!("{name}-{w}.png"));
                mapkit::write_new(&path, &mapkit::encode_rgba(w, h, &pixels).unwrap()).unwrap();
            }
            frames.push(pixels);
        }
        let changed = frames[0]
            .iter()
            .zip(&frames[1])
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > (w * h) as usize / 3);
        let world_ink = frames[4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                let x = *index as u32 % w;
                let y = *index as u32 / w;
                x > 215 && x < w - 285 && y > 110 && y < h - 38
            })
            .fold([0usize; 3], |mut n, (_, p)| {
                n[0] += usize::from(p[1] > 170 && p[0] < 145 && p[2] > 130);
                n[1] += usize::from(p[2] > 230 && p[0] < 130 && p[1] > 160);
                n[2] += usize::from(p[2] > 230 && p[0] > 160 && p[1] < 180);
                n
            });
        assert!(
            world_ink[0] > 200 && world_ink[1] > 30 && world_ink[2] > 30,
            "world route and portals {world_ink:?} at {w} × {h}"
        );
        let route_ink = frames[3]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(frames[2].as_chunks::<4>().0)
            .enumerate()
            .filter(|(index, (pixel, old))| {
                let x = *index as u32 % w;
                let y = *index as u32 / w;
                x > 215
                    && x < w - 295
                    && y > 115
                    && y < h - 40
                    && pixel != old
                    && pixel[1] > 170
                    && pixel[0] < 145
                    && pixel[2] > 130
            })
            .count();
        assert!(
            route_ink > 700,
            "only {route_ink} route pixels at {w} × {h}"
        );
    }
}

impl View {
    fn label(&mut self, text: &str, x: f32) -> Pos2 {
        let mut frame = self.output(vec![]);
        frame.textures_delta.clear();
        frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.pos.x >= x && t.galley.text() == text => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing label {text}"))
    }
}

#[test]
fn typing_a_canvas_width_never_shrinks_items_to_the_first_digit() {
    let mut v = View::new([1000, 650]);
    v.draw(vec![]);
    let old = v.app.layout.doc.value.clone();
    let canvas = v.label("Холст", 750.);
    v.click(canvas);
    v.draw(vec![]);
    let field = v.label("528", 750.);
    v.click(field);
    v.key(Key::A, Modifiers::COMMAND);
    for digit in ["8", "0", "0"] {
        v.draw(vec![Event::Text(digit.into())]);
    }
    v.key(Key::Enter, Modifiers::NONE);
    assert_eq!(v.app.layout.doc.value.width, 800);
    assert_eq!(v.app.layout.doc.value.items[1], old.items[1]);
    v.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(v.app.layout.doc.value, old);
}

#[test]
fn pasted_caption_survives_roundtrip_and_undo_cannot_cross_objects_or_files() {
    let mut v = View::new([1000, 650]);
    v.draw(vec![]);
    let caption = v.label("Применить", 750.);
    v.click(caption);
    assert!(v.ctx.text_edit_focused());
    let first = v.ctx.memory(|m| m.focused());
    v.key(Key::A, Modifiers::COMMAND);
    let text = "А".repeat(200);
    v.draw(vec![Event::Paste(text.clone())]);
    let saved = v.app.layout.doc.value.encode().unwrap();
    let reopened = Document::decode(&saved).unwrap();
    assert_eq!(reopened.items.last().unwrap().text, text);
    let cancel = v.label("Отменить", 220.);
    v.click(cancel);
    v.draw(vec![]);
    let other = v.label("Отменить", 750.);
    v.click(other);
    let second = v.ctx.memory(|m| m.focused());
    assert!(second.is_some() && second != first);
    v.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(v.app.layout.doc.value.items[7].text, "Отменить");
    v.app.layout = Interface::default();
    v.draw(vec![]);
    let new_caption = v.label("Применить", 750.);
    v.click(new_caption);
    let third = v.ctx.memory(|m| m.focused());
    assert!(third.is_some() && third != first && third != second);
}

#[test]
fn clip_focus_does_not_change_runtime_keys_with_spaces() {
    let mut v = View::new([1000, 650]);
    let mut asset = sprites::sample();
    asset.clips[0].name = " vent ".into();
    v.app.motion = Timeline::from(&v.ctx, Project::new(asset));
    v.app.select(Page::Motion);
    v.draw(vec![]);
    v.draw(vec![]);
    v.click(pos2(865., 190.));
    assert!(v.ctx.text_edit_focused());
    v.click(pos2(440., 98.));
    assert!(!v.ctx.text_edit_focused());
    assert!(!v.app.motion.doc.dirty());
    assert_eq!(v.app.motion.doc.value.clips[0].name, " vent ");
    v.app.motion.doc.value.encode().unwrap();
}

#[test]
fn deleting_a_dragged_item_does_not_move_its_successor() {
    let mut v = View::new([1000, 650]);
    v.draw(vec![]);
    v.draw(vec![]);
    let mut original = v.app.layout.doc.value.clone();
    original.items.pop();
    let start = pos2(617., 474.);
    let end = start - vec2(95., 15.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    v.draw(vec![Event::PointerMoved(start), button(start, true)]);
    v.draw(vec![Event::PointerMoved(end)]);
    v.key(Key::Delete, Modifiers::NONE);
    v.draw(vec![button(end, false)]);
    assert_eq!(v.app.layout.doc.value, original);
}

#[test]
fn logic_only_close_restores_dirty_designers_without_discarding_work() {
    for page in [Page::Ui, Page::Motion] {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx, None);
        studio.open_design(&ctx, None);
        let desk = studio.designer.as_mut().unwrap();
        match page {
            Page::Ui => desk.layout.doc.value.items[1].text.push('!'),
            Page::Motion => desk.motion.doc.value.clips[0].frames[0].ms += 1,
        }
        let mut input = RawInput::default();
        let root = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        root.minimized = Some(true);
        root.events.push(ViewportEvent::Close);
        let output = ctx.run_logic(&input, |ctx| studio.guard_close(ctx));
        let commands = &output.viewport_commands[&ViewportId::ROOT];
        assert!(commands.contains(&ViewportCommand::CancelClose));
        assert!(commands.contains(&ViewportCommand::Minimized(false)));
        let desk = studio.designer.as_ref().unwrap();
        assert!(matches!(desk.pending, Some(Intent::Leave(Exit::Quit))));
        assert!(desk.dirty(page));
        assert!(!studio.closing);
    }
}
