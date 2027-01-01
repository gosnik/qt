//! Offscreen graph layer. Only the visible dock submits a scene. The image
//! survives idle frames, while the project retains the graph and camera pose.
mod world;
use bevy::{
    asset::RenderAssetUsages,
    camera::{
        RenderTarget,
        visibility::{NoFrustumCulling, RenderLayers},
    },
    mesh::Indices,
    prelude::*,
    render::render_resource::{PrimitiveTopology, TextureFormat},
};
use bevy_egui::{EguiTextureHandle, EguiUserTextures};
use std::{collections::HashMap, sync::Arc};
pub use world::{CameraMotion, WorldOverlay, WorldPick};

const FIRST_GRAPH_LAYER: usize = 1;
// Leave layer zero to the window camera. A graph target needs its own layer so
// cameras and meshes from simultaneously visible graphs cannot see each other.
const MAX_TARGETS: usize = 16;
const MAX_SIDE: f32 = 4096.;
const MIN_REQUEST_RATE: u32 = 15;
const MAX_REQUEST_RATE: u32 = 120;

#[derive(PartialEq)]
struct Quad {
    center: egui::Pos2,
    half_x: Vec2,
    half_y: Vec2,
    depth: f32,
    color: egui::Color32,
}

struct Model {
    mesh: Arc<Mesh>,
    camera: Transform,
}

impl PartialEq for Model {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.mesh, &other.mesh) && self.camera == other.camera
    }
}

#[derive(PartialEq)]
pub struct Scene {
    model: Option<Model>,
    owner: egui::Id,
    size: egui::Vec2,
    scale: f32,
    quads: Vec<Quad>,
    world: Option<world::WorldScene>,
    background: egui::Color32,
}
impl Scene {
    pub fn new(owner: egui::Id, size: egui::Vec2, dpi: f32, background: egui::Color32) -> Self {
        Self {
            owner,
            size,
            scale: dpi.min(MAX_SIDE / size.max_elem()),
            quads: vec![],
            model: None,
            world: None,
            background,
        }
    }

    /// The source is normalized to a unit sphere. Fit the narrower axis
    /// so re-docking to a tall panel keeps the entire model visible.
    pub fn model(mut self, mesh: Arc<Mesh>, yaw: f32, pitch: f32, zoom: f32) -> Self {
        let aspect = self.size.x / self.size.y;
        let half = (PerspectiveProjection::default().fov * 0.5).tan();
        let fit = 1.12 / (half * aspect.min(1.)).atan().sin();
        let rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch);
        let distance = (fit / zoom).clamp(1.15, 900.);
        self.model = Some(Model {
            mesh,
            camera: Transform::from_translation(rotation * Vec3::Z * distance)
                .looking_at(Vec3::ZERO, Vec3::Y),
        });
        self
    }

    pub fn pixels_per_point(&self) -> f32 {
        self.scale
    }

    pub fn rect(&mut self, rect: egui::Rect, color: egui::Color32, depth: f32) {
        if rect.intersects(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)) {
            self.quads.push(Quad {
                center: rect.center(),
                half_x: Vec2::X * (rect.width() * 0.5),
                half_y: Vec2::Y * (rect.height() * 0.5),
                depth,
                color,
            });
        }
    }
    pub fn line(&mut self, a: egui::Pos2, b: egui::Pos2, color: egui::Color32, width: f32) {
        if !egui::Rect::from_two_pos(a, b)
            .expand(width)
            .intersects(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size))
        {
            return;
        }
        let d = b - a;
        let length = d.length();
        if length < 0.5 {
            return;
        }
        self.quads.push(Quad {
            center: a + d * 0.5,
            // Egui's Y axis points down. Build both axes in Bevy space.
            half_x: Vec2::new(d.x, -d.y) * 0.5,
            half_y: Vec2::new(d.y, d.x) * (width * 0.5 / length),
            depth: 0.,
            color,
        });
    }

    fn pixels(&self) -> UVec2 {
        UVec2::new(
            (self.size.x * self.scale).round() as u32,
            (self.size.y * self.scale).round() as u32,
        )
        .max(UVec2::ONE)
    }
    // Geometry is already clipped to one panel. Submit it as one ordered
    // triangle list rather than updating an ECS entity for each wire segment.
    fn mesh(&self) -> Mesh {
        if let Some(model) = &self.model {
            return (*model.mesh).clone();
        }
        if let Some(world) = &self.world {
            return world.mesh();
        }
        let count = self.quads.len();
        let mut vertices = Vec::with_capacity(count * 4);
        let mut colors = Vec::with_capacity(count * 4);
        let mut indices = Vec::with_capacity(count * 6);
        let origin = self.size.to_pos2() * 0.5;
        let mut tint = None;
        for q in &self.quads {
            let offset = (q.center - origin) * self.scale;
            let center = Vec2::new(offset.x, -offset.y);
            let x = q.half_x * self.scale;
            let y = q.half_y * self.scale;
            let base = vertices.len() as u32;
            for corner in [
                center - x - y,
                center + x - y,
                center + x + y,
                center - x + y,
            ] {
                vertices.push([corner.x, corner.y, q.depth]);
            }
            let linear = match tint {
                Some((previous, value)) if previous == q.color => value,
                _ => {
                    let value = color(q.color).to_linear().to_f32_array();
                    tint = Some((q.color, value));
                    value
                }
            };
            colors.extend([linear; 4]);
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vertices)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0f32; 2]; count * 4])
        .with_inserted_indices(Indices::U32(indices))
    }
}

fn color(c: egui::Color32) -> Color {
    Color::srgb_u8(c.r(), c.g(), c.b())
}

struct Target {
    image: Handle<Image>,
    texture: egui::TextureId,
    camera: Entity,
    geometry: Option<(Entity, Handle<Mesh>)>,
    scene: Scene,
    layer: usize,
    frames: u8,
}

#[derive(Default, Resource)]
pub struct Viewport {
    elapsed: std::time::Duration,
    submitted: HashMap<egui::Id, Scene>,
    targets: HashMap<egui::Id, Target>,
    requested_rate: Option<u32>,
}

/// Result of drawing an owner into the graph viewport.
///
/// `AtCapacity` is deliberately not queued for rendering or repainting. The
/// caller may use it to expose a higher-level dock notification if desired.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresentResult {
    Ready,
    Warming,
    AtCapacity,
}

impl Viewport {
    pub fn begin(&mut self, elapsed: std::time::Duration) {
        self.elapsed = elapsed;
        self.submitted.clear();
        self.requested_rate = None;
    }

    /// Keep the visible simulation reactive at up to `hz` for this frame.
    ///
    /// Callers request only while motion or a transition is active. Multiple
    /// surfaces compose by selecting the highest request, and [`Self::begin`]
    /// clears it before the next egui pass.
    pub fn request_rate(&mut self, hz: u32) {
        let hz = hz.clamp(MIN_REQUEST_RATE, MAX_REQUEST_RATE);
        self.requested_rate = Some(self.requested_rate.unwrap_or_default().max(hz));
    }

    pub fn requested_rate(&self) -> Option<u32> {
        self.requested_rate
    }
    pub fn present(
        &mut self,
        scene: Scene,
        painter: &egui::Painter,
        rect: egui::Rect,
    ) -> PresentResult {
        let slot = painter.add(egui::Shape::Noop);
        self.present_at(scene, painter, rect, slot)
    }
    /// Reserve the image before queuing egui labels and interaction feedback.
    pub fn present_at(
        &mut self,
        scene: Scene,
        painter: &egui::Painter,
        rect: egui::Rect,
        slot: egui::layers::ShapeIdx,
    ) -> PresentResult {
        if !self.submitted.contains_key(&scene.owner) && self.submitted.len() == MAX_TARGETS {
            painter.set(slot, egui::Shape::rect_filled(rect, 0., scene.background));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("Graph view limit reached ({MAX_TARGETS} visible views)"),
                egui::FontId::proportional(14.),
                egui::Color32::GRAY,
            );
            PresentResult::AtCapacity
        } else if let Some(target) = self.targets.get(&scene.owner) {
            painter.set(
                slot,
                egui::Shape::image(
                    target.texture,
                    rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                ),
            );
            self.submitted.insert(scene.owner, scene);
            PresentResult::Ready
        } else {
            painter.set(slot, egui::Shape::rect_filled(rect, 0., scene.background));
            painter.ctx().request_repaint();
            self.submitted.insert(scene.owner, scene);
            PresentResult::Warming
        }
    }
}

fn release_target(
    target: Target,
    commands: &mut Commands,
    images: &mut Assets<Image>,
    textures: &mut EguiUserTextures,
) {
    commands.entity(target.camera).despawn();
    if let Some((id, _)) = target.geometry {
        commands.entity(id).despawn();
    }
    textures.remove_image(target.image.id());
    images.remove(target.image.id());
}

// Consume the final egui pass in PostUpdate, before Bevy updates camera matrices
// and propagates transforms. Never keep a render target for a hidden tab.
#[allow(clippy::too_many_arguments)]
pub fn sync(
    mut viewport: ResMut<Viewport>,
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut textures: ResMut<EguiUserTextures>,
    mut cameras: Query<&mut Camera>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut surfaces: ResMut<Assets<StandardMaterial>>,
) {
    let submitted = std::mem::take(&mut viewport.submitted);
    let hidden: Vec<_> = viewport
        .targets
        .keys()
        .filter(|owner| !submitted.contains_key(*owner))
        .copied()
        .collect();
    for owner in hidden {
        let target = viewport
            .targets
            .remove(&owner)
            .expect("listed target exists");
        release_target(target, &mut commands, &mut images, &mut textures);
    }
    for (owner, scene) in submitted {
        let size = scene.pixels();
        let make_image =
            || Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
        let clear = ClearColorConfig::Custom(color(scene.background));
        if viewport
            .targets
            .get(&owner)
            .is_some_and(|old| old.scene.model.is_some() != scene.model.is_some())
            && let Some(old) = viewport.targets.remove(&owner)
        {
            release_target(old, &mut commands, &mut images, &mut textures);
        }
        let is_new = !viewport.targets.contains_key(&owner);
        if is_new && viewport.targets.len() == MAX_TARGETS {
            continue;
        }
        let layer_index = if let Some(target) = viewport.targets.get(&owner) {
            target.layer
        } else {
            (FIRST_GRAPH_LAYER..FIRST_GRAPH_LAYER + MAX_TARGETS)
                .find(|layer| {
                    !viewport
                        .targets
                        .values()
                        .any(|target| target.layer == *layer)
                })
                .expect("target slot checked below")
        };
        let layer = RenderLayers::layer(layer_index);
        let mut reuse_mesh = false;
        let mut target = if let Some(mut old) = viewport.targets.remove(&owner) {
            if scene == old.scene {
                if old.frames > 0 {
                    old.frames -= 1;
                }
                if old.frames == 0
                    && let Ok(mut camera) = cameras.get_mut(old.camera)
                    && camera.is_active
                {
                    camera.is_active = false;
                }
                viewport.targets.insert(owner, old);
                continue;
            }
            if old.scene.pixels() != size
                && let Some(mut image) = images.get_mut(&old.image)
            {
                *image = make_image();
            }
            if let Ok(mut camera) = cameras.get_mut(old.camera) {
                camera.is_active = true;
                camera.clear_color = clear;
            }
            if let (Some(a), Some(b)) = (&old.scene.world, &scene.world) {
                reuse_mesh = a.same_geometry(b);
            }
            if let (Some(a), Some(b)) = (&old.scene.model, &scene.model) {
                reuse_mesh = Arc::ptr_eq(&a.mesh, &b.mesh);
            }
            old.scene = scene;
            old.frames = old.frames.max(2);
            old
        } else {
            let image = images.add(make_image());
            let texture = textures.add_image(EguiTextureHandle::Strong(image.clone()));
            let camera = commands
                .spawn((
                    Camera {
                        order: -1,
                        clear_color: clear,
                        ..default()
                    },
                    Msaa::Off,
                    RenderTarget::Image(image.clone().into()),
                    layer.clone(),
                ))
                .id();
            if scene.model.is_some() {
                commands.entity(camera).insert((
                    Camera3d::default(),
                    bevy::core_pipeline::tonemapping::Tonemapping::None,
                ));
            } else {
                commands.entity(camera).insert(Camera2d);
            }
            // Keep the initial target active during asynchronous pipeline warmup.
            Target {
                image,
                texture,
                camera,
                geometry: None,
                scene,
                layer: layer_index,
                frames: 12,
            }
        };
        if let Some(model) = &target.scene.model {
            commands.entity(target.camera).insert(model.camera);
        } else if let Some(camera) = target.scene.world_camera() {
            commands.entity(target.camera).insert(camera);
        }
        if reuse_mesh {
            viewport.targets.insert(owner, target);
            continue;
        }
        if target.scene.model.is_none()
            && target.scene.quads.is_empty()
            && target
                .scene
                .world
                .as_ref()
                .is_none_or(world::WorldScene::is_empty)
        {
            if let Some((id, _)) = target.geometry.take() {
                commands.entity(id).despawn();
            }
        } else if let Some((_, handle)) = &target.geometry {
            if let Some(mut mesh) = meshes.get_mut(handle) {
                *mesh = target.scene.mesh();
            }
        } else {
            let handle = meshes.add(target.scene.mesh());
            let mut object = commands.spawn((NoFrustumCulling, layer));
            if target.scene.model.is_some() {
                object.insert((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(surfaces.add(StandardMaterial {
                        unlit: true,
                        cull_mode: None,
                        ..default()
                    })),
                ));
            } else {
                object.insert((
                    Mesh2d(handle.clone()),
                    MeshMaterial2d(materials.add(ColorMaterial::default())),
                ));
            }
            let entity = object.id();
            target.geometry = Some((entity, handle));
        }
        viewport.targets.insert(owner, target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_wire_preserves_endpoints_and_physical_width() {
        let mut scene = Scene::new(
            egui::Id::new("wire"),
            egui::vec2(100., 100.),
            2.,
            egui::Color32::BLACK,
        );
        scene.line(
            egui::pos2(10., 20.),
            egui::pos2(40., 60.),
            egui::Color32::WHITE,
            3.,
        );
        let mesh = scene.mesh();
        let vertices = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        let at = |n: usize| Vec3::from_array(vertices[n]).truncate();
        assert!(((at(0) + at(3)) * 0.5).abs_diff_eq(Vec2::new(-80., 60.), 0.001));
        assert!(((at(1) + at(2)) * 0.5).abs_diff_eq(Vec2::new(-20., -20.), 0.001));
        assert!(((at(0) - at(3)).length() - 6.).abs() < 0.001);
    }

    #[test]
    fn high_dpi_target_sleeps_resizes_and_releases_on_hide() {
        let mut app = App::new();
        app.init_resource::<Viewport>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<EguiUserTextures>()
            .add_systems(Update, sync);
        let submit = |app: &mut App, scale| {
            let mut scene = Scene::new(
                egui::Id::new("north"),
                egui::vec2(300., 200.),
                scale,
                egui::Color32::BLACK,
            );
            for x in [100., -200.] {
                scene.rect(
                    egui::Rect::from_center_size(egui::pos2(x, 80.), egui::vec2(10., 10.)),
                    egui::Color32::WHITE,
                    1.,
                );
            }
            app.world_mut()
                .resource_mut::<Viewport>()
                .submitted
                .insert(scene.owner, scene);
            app.update();
        };
        submit(&mut app, 2.);
        let target = app
            .world()
            .resource::<Viewport>()
            .targets
            .get(&egui::Id::new("north"))
            .unwrap();
        let (camera, image) = (target.camera, target.image.id());
        let (geometry, handle) = target.geometry.clone().unwrap();
        let positions = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(&handle)
            .unwrap()
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        assert_eq!(positions.len(), 4);
        assert_eq!(positions[0], [-110., 30., 1.]);
        assert_eq!(positions[2], [-90., 50., 1.]);
        for _ in 0..20 {
            submit(&mut app, 2.);
        }
        assert!(!app.world().get::<Camera>(camera).unwrap().is_active);
        submit(&mut app, 1.5);
        assert!(app.world().get::<Camera>(camera).unwrap().is_active);
        assert_eq!(
            app.world()
                .resource::<Assets<Image>>()
                .get(image)
                .unwrap()
                .width(),
            450
        );
        app.update();
        assert!(app.world().get::<Camera>(camera).is_none());
        assert!(app.world().get_entity(geometry).is_err());
        assert!(app.world().resource::<Assets<Image>>().get(image).is_none());
        assert!(
            app.world()
                .resource::<EguiUserTextures>()
                .image_id(image)
                .is_none()
        );
    }

    #[test]
    fn owners_keep_separate_targets_and_hidden_owner_releases_its_slot() {
        let mut app = App::new();
        app.init_resource::<Viewport>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<EguiUserTextures>()
            .add_systems(Update, sync);
        let submit = |app: &mut App, names: &[&str]| {
            let viewport = &mut *app.world_mut().resource_mut::<Viewport>();
            for name in names {
                let scene = Scene::new(
                    egui::Id::new(*name),
                    egui::vec2(20., 20.),
                    1.,
                    egui::Color32::BLACK,
                );
                viewport.submitted.insert(scene.owner, scene);
            }
            app.update();
        };
        submit(&mut app, &["north", "south"]);
        let viewport = app.world().resource::<Viewport>();
        let north = viewport.targets.get(&egui::Id::new("north")).unwrap();
        let south = viewport.targets.get(&egui::Id::new("south")).unwrap();
        assert_ne!(north.image, south.image);
        assert_ne!(north.layer, south.layer);
        let south_camera = south.camera;

        submit(&mut app, &["north"]);
        assert!(
            app.world()
                .resource::<Viewport>()
                .targets
                .contains_key(&egui::Id::new("north"))
        );
        assert!(app.world().get_entity(south_camera).is_err());
    }
}

#[cfg(test)]
mod model_lifecycle_tests {
    use super::*;

    #[test]
    fn orbit_reuses_3d_geometry_and_hidden_model_releases_its_target() {
        let mut app = App::new();
        app.init_resource::<Viewport>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<EguiUserTextures>()
            .add_systems(Update, sync);
        let mesh = Arc::new(Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        ));
        let model_id = egui::Id::new("model");
        let flat_id = egui::Id::new("flat");
        let submit = |app: &mut App, yaw: Option<f32>| {
            let viewport = &mut *app.world_mut().resource_mut::<Viewport>();
            let mut flat = Scene::new(flat_id, egui::vec2(300., 200.), 1., egui::Color32::BLACK);
            flat.rect(
                egui::Rect::from_min_size(egui::pos2(10., 10.), egui::vec2(20., 20.)),
                egui::Color32::WHITE,
                0.,
            );
            viewport.submitted.insert(flat_id, flat);
            if let Some(yaw) = yaw {
                let model = Scene::new(model_id, egui::vec2(300., 200.), 1., egui::Color32::BLACK)
                    .model(mesh.clone(), yaw, 0.2, 1.);
                viewport.submitted.insert(model_id, model);
            }
            app.update();
        };
        submit(&mut app, Some(0.));
        let targets = &app.world().resource::<Viewport>().targets;
        let model = &targets[&model_id];
        let camera = model.camera;
        let (geometry, handle) = model.geometry.clone().unwrap();
        let flat_camera = targets[&flat_id].camera;
        let flat_geometry = targets[&flat_id].geometry.as_ref().unwrap().0;
        assert!(app.world().get::<Camera3d>(camera).is_some());
        assert!(matches!(
            app.world().get::<Projection>(camera),
            Some(Projection::Perspective(_))
        ));
        assert!(app.world().get::<Mesh3d>(geometry).is_some());
        assert!(app.world().get::<Mesh2d>(geometry).is_none());
        assert!(app.world().get::<Camera2d>(flat_camera).is_some());
        assert!(app.world().get::<Mesh2d>(flat_geometry).is_some());
        let before = *app.world().get::<Transform>(camera).unwrap();
        submit(&mut app, Some(0.8));
        let model = &app.world().resource::<Viewport>().targets[&model_id];
        assert_eq!(model.geometry.as_ref().unwrap().0, geometry);
        assert_eq!(model.geometry.as_ref().unwrap().1, handle);
        assert_ne!(*app.world().get::<Transform>(camera).unwrap(), before);
        for _ in 0..20 {
            submit(&mut app, Some(0.8));
        }
        assert!(!app.world().get::<Camera>(camera).unwrap().is_active);
        submit(&mut app, None);
        assert!(app.world().get_entity(camera).is_err());
        assert!(app.world().get_entity(geometry).is_err());
        assert!(app.world().get::<Camera2d>(flat_camera).is_some());
        assert!(app.world().get::<Mesh2d>(flat_geometry).is_some());
    }
}
