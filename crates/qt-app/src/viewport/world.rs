//! A y-down workspace in logical units. Only the Bevy boundary flips y.
//! The physical texture can be capped or resized without changing the view.
use super::*;
use egui::{Color32, Pos2, Rect, Vec2 as Points};

#[derive(PartialEq)]
struct Plate {
    rect: Rect,
    radius: f32,
    fill: Color32,
}

#[derive(PartialEq)]
pub(super) struct WorldScene {
    center: Points,
    zoom: f32,
    plates: Vec<Plate>,
}

/// Only the owning visible map advances its motion. Time<Real> remains
/// independent of paused or rate-adjusted simulations in other docks.
pub struct CameraMotion {
    start: std::time::Duration,
    from: (Points, f32),
    to: (Points, f32),
}

/// Restore the portion of the world texture under a foreground label.
/// Otherwise all egui labels (including lower projects) float above all
/// Bevy geometry. Reuse a single target and avoid a second scene pass.
pub struct WorldOverlay {
    image: Option<egui::TextureId>,
    viewport: Rect,
    covered: Rect,
}

impl WorldOverlay {
    pub fn cover(&mut self, painter: &egui::Painter, rect: Rect, radius: u8, fill: Color32) {
        if rect.intersects(self.covered) {
            if let Some(image) = self.image {
                let uv = |p: Pos2| ((p - self.viewport.min) / self.viewport.size()).to_pos2();
                painter.add(
                    egui::epaint::RectShape::filled(rect, radius, Color32::WHITE)
                        .with_texture(image, Rect::from_min_max(uv(rect.min), uv(rect.max))),
                );
            } else {
                painter.rect_filled(rect, radius, fill);
            }
        }
        self.covered = self.covered.union(rect);
    }
}

impl Viewport {
    pub fn overlay(&self, scene: &Scene, viewport: Rect) -> WorldOverlay {
        WorldOverlay {
            image: self.targets.get(&scene.owner).map(|t| t.texture),
            viewport,
            covered: Rect::NOTHING,
        }
    }

    pub fn move_camera(&self, from: (Points, f32), to: (Points, f32)) -> CameraMotion {
        CameraMotion {
            start: self.elapsed,
            from,
            to,
        }
    }

    pub fn sample_camera(
        &mut self,
        motion: &mut Option<CameraMotion>,
        reduced: bool,
    ) -> Option<(Points, f32)> {
        let path = motion.as_ref()?;
        let elapsed = self.elapsed.saturating_sub(path.start);
        if reduced || elapsed >= std::time::Duration::from_millis(220) {
            return motion.take().map(|path| path.to);
        }
        self.request_rate(120);
        let t = 1. - (1. - elapsed.as_secs_f32() / 0.22).powi(3);
        Some((
            path.from.0 + (path.to.0 - path.from.0) * t,
            path.from.1 + (path.to.1 - path.from.1) * t,
        ))
    }
}

/// Logical hit testing against the same rounded world plates as the mesh.
/// A later solid plate occludes earlier targets even when it has no action.
pub struct WorldPick<T> {
    point: Option<Pos2>,
    hit: Option<T>,
}

impl<T> WorldPick<T> {
    pub fn offer(&mut self, bounds: Rect, radius: f32, target: impl FnOnce(Pos2) -> Option<T>) {
        let Some(point) = self.point.filter(|p| bounds.contains(*p)) else {
            return;
        };
        let radius = radius.clamp(0., bounds.size().min_elem() * 0.5);
        let inner = bounds.shrink(radius);
        if point.distance_sq(inner.clamp(point)) <= radius * radius {
            self.hit = target(point);
        }
    }

    pub fn finish(self) -> Option<T> {
        self.hit
    }
}

impl Scene {
    pub fn world(
        owner: egui::Id,
        size: Points,
        dpi: f32,
        background: Color32,
        center: Points,
        zoom: f32,
    ) -> Self {
        let mut scene = Self::new(owner, size, dpi, background);
        scene.world = Some(WorldScene {
            center,
            zoom,
            plates: Vec::new(),
        });
        scene
    }

    pub fn picker<T>(&self, local: Option<Points>) -> WorldPick<T> {
        WorldPick {
            point: local.and_then(|p| self.unproject(p)),
            hit: None,
        }
    }

    pub fn plate(&mut self, rect: Rect, radius: f32, fill: Color32) {
        if let Some(world) = &mut self.world {
            world.plates.push(Plate {
                rect,
                radius: radius.max(0.).min(rect.size().min_elem() * 0.5),
                fill,
            });
        }
    }

    /// Unproject against this frame's Bevy camera, even before its offscreen
    /// image is ready. The pointer is local to the logical viewport.
    pub fn unproject(&self, local: Points) -> Option<Pos2> {
        let (transform, mut projection) = self.world_camera()?;
        if !Rect::from_min_size(Pos2::ZERO, self.size).contains(local.to_pos2())
            || self.size.min_elem() <= 0.
        {
            return None;
        }
        let pixels = self.pixels();
        projection.update(pixels.x as f32, pixels.y as f32);
        let ndc = Vec3::new(
            2. * local.x / self.size.x - 1.,
            1. - 2. * local.y / self.size.y,
            0.,
        );
        let view = projection
            .get_clip_from_view()
            .inverse()
            .project_point3(ndc);
        let point = transform.transform_point(view);
        point.is_finite().then(|| egui::pos2(point.x, -point.y))
    }

    pub(super) fn world_camera(&self) -> Option<(Transform, Projection)> {
        let world = self.world.as_ref()?;
        let extent = self.size / world.zoom;
        Some((
            Transform::from_xyz(world.center.x, -world.center.y, 0.),
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: bevy::camera::ScalingMode::Fixed {
                    width: extent.x,
                    height: extent.y,
                },
                ..OrthographicProjection::default_2d()
            }),
        ))
    }
}

impl WorldScene {
    pub(super) fn is_empty(&self) -> bool {
        self.plates.is_empty()
    }
    pub(super) fn same_geometry(&self, other: &Self) -> bool {
        self.plates == other.plates
    }
    pub(super) fn mesh(&self) -> Mesh {
        let mut vertices = Vec::with_capacity(self.plates.len() * 4);
        let mut colors = Vec::with_capacity(vertices.capacity());
        let mut indices = Vec::with_capacity(self.plates.len() * 6);
        let mut tint = None;
        for Plate { rect, radius, fill } in &self.plates {
            let start = vertices.len() as u32;
            let mut push = |p: Pos2| vertices.push([p.x, -p.y, 0.0]);
            if *radius == 0. {
                for p in [
                    rect.left_top(),
                    rect.left_bottom(),
                    rect.right_bottom(),
                    rect.right_top(),
                ] {
                    push(p);
                }
            } else {
                let inner = rect.shrink(*radius);
                for (quadrant, corner) in [
                    inner.right_top(),
                    inner.left_top(),
                    inner.left_bottom(),
                    inner.right_bottom(),
                ]
                .into_iter()
                .enumerate()
                {
                    for step in 0..=6 {
                        let angle =
                            -((quadrant * 6 + step) as f32) * std::f32::consts::FRAC_PI_2 / 6.;
                        push(corner + Points::angled(angle) * *radius);
                    }
                }
            }
            let end = vertices.len() as u32;
            for i in start + 2..end {
                indices.extend([start, i - 1, i]);
            }
            let linear = match tint {
                Some((old, value)) if old == *fill => value,
                _ => {
                    let value = color(*fill).to_linear().to_f32_array();
                    tint = Some((*fill, value));
                    value
                }
            };
            colors.resize(vertices.len(), linear);
        }
        let count = vertices.len();
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vertices)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0f32; 2]; count])
        .with_inserted_indices(Indices::U32(indices))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport_app() -> App {
        let mut app = App::new();
        app.init_resource::<Viewport>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<EguiUserTextures>()
            .add_systems(Update, sync);
        app
    }

    fn scene(owner: &str, size: Points, dpi: f32, center: Points, zoom: f32) -> Scene {
        let mut scene = Scene::world(
            egui::Id::new(owner),
            size,
            dpi,
            Color32::BLACK,
            center,
            zoom,
        );
        scene.plate(
            Rect::from_min_size(egui::pos2(10.25, 20.5), egui::vec2(30.75, 40.125)),
            0.,
            Color32::WHITE,
        );
        scene
    }

    fn submit(app: &mut App, scene: Scene) {
        app.world_mut()
            .resource_mut::<Viewport>()
            .submitted
            .insert(scene.owner, scene);
        app.update();
    }

    #[test]
    fn frontmost_world_plate_masks_lower_actions_but_rounded_corners_do_not() {
        let size = egui::vec2(6000., 3000.);
        let scene = scene("stack", size, 1.5, Points::ZERO, 2.);
        let mut pick = scene.picker(Some(size * 0.5));
        let base = Rect::from_center_size(Pos2::ZERO, Points::splat(50.));
        pick.offer(base, 5., |_| Some("back"));
        let corner = Rect::from_min_size(egui::pos2(-1., -1.), Points::splat(40.));
        pick.offer(corner, 10., |_| Some("corner"));
        assert_eq!(pick.finish(), Some("back"));

        let mut pick = scene.picker(Some(size * 0.5));
        pick.offer(base, 5., |_| Some("hidden file"));
        pick.offer(base, 5., |_| None);
        assert_eq!(pick.finish(), None);

        let mut pick = scene.picker(Some(size * 0.5));
        pick.offer(base, 5., |_| Some("project"));
        pick.offer(base.shrink(10.), 3., |_| Some("front file"));
        assert_eq!(pick.finish(), Some("front file"));
    }

    #[test]
    fn unproject_uses_logical_pointer_units_at_fractional_and_capped_sizes() {
        for size in [egui::vec2(333.25, 200.5), egui::vec2(6000., 3800.)] {
            let scene = scene("pick", size, 1.5, egui::vec2(-220., 350.), 2.);
            let point = scene.unproject(size * 0.5 + egui::vec2(60., -80.)).unwrap();
            assert!(point.distance(egui::pos2(-190., 310.)) < 0.001);
            assert!(scene.unproject(size + Points::splat(1.)).is_none());
        }
    }

    #[test]
    fn camera_motion_stops_requesting_frames_at_rest_or_with_reduced_motion() {
        let mut viewport = Viewport::default();
        let start = (Points::ZERO, 1.);
        let end = (Points::splat(80.), 2.);
        let mut path = Some(viewport.move_camera(start, end));
        viewport.begin(std::time::Duration::from_millis(110));
        assert_eq!(
            viewport.sample_camera(&mut path, false),
            Some((Points::splat(70.), 1.875))
        );
        assert_eq!(viewport.requested_rate(), Some(120));
        viewport.begin(std::time::Duration::from_millis(220));
        assert_eq!(viewport.sample_camera(&mut path, false), Some(end));
        assert!(path.is_none());
        let mut path = Some(viewport.move_camera(end, start));
        assert_eq!(viewport.sample_camera(&mut path, true), Some(start));
        assert!(path.is_none());
        assert_eq!(viewport.requested_rate(), None);
    }

    #[test]
    fn fractional_world_projection_and_positions_stay_in_logical_units() {
        let scene = scene(
            "fractional-world",
            egui::vec2(333.25, 200.5),
            1.5,
            egui::vec2(12.25, -9.75),
            1.25,
        );

        assert_eq!(scene.pixels(), UVec2::new(500, 301));
        let (transform, Projection::Orthographic(projection)) = scene.world_camera().unwrap()
        else {
            panic!("world scenes always have an orthographic camera");
        };
        assert!(
            transform
                .translation
                .abs_diff_eq(Vec3::new(12.25, 9.75, 0.), 0.0001)
        );
        let bevy::camera::ScalingMode::Fixed { width, height } = projection.scaling_mode else {
            panic!("world camera uses a fixed logical extent");
        };
        assert!((width - 266.6).abs() < 0.001);
        assert!((height - 160.4).abs() < 0.001);

        let mesh = scene.mesh();
        let positions = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        assert_eq!(positions[0], [10.25, -20.5, 0.]);
        assert_eq!(positions[2], [41., -60.625, 0.]);
    }

    #[test]
    fn capped_target_keeps_the_world_projection_and_geometry_uncapped() {
        let scene = scene(
            "capped-world",
            egui::vec2(8192., 3072.),
            2.,
            egui::vec2(-300., 125.),
            2.,
        );

        assert_eq!(scene.pixels(), UVec2::new(4096, 1536));
        let (transform, Projection::Orthographic(projection)) = scene.world_camera().unwrap()
        else {
            panic!("world scenes always have an orthographic camera");
        };
        assert!(
            transform
                .translation
                .abs_diff_eq(Vec3::new(-300., -125., 0.), 0.0001)
        );
        let bevy::camera::ScalingMode::Fixed { width, height } = projection.scaling_mode else {
            panic!("world camera uses a fixed logical extent");
        };
        assert_eq!((width, height), (4096., 1536.));
        let mesh = scene.mesh();
        let positions = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        assert_eq!(positions[0], [10.25, -20.5, 0.]);
    }

    #[test]
    fn panning_a_world_updates_its_camera_without_replacing_geometry() {
        let mut app = viewport_app();
        submit(
            &mut app,
            scene(
                "panned-world",
                egui::vec2(400., 240.),
                1.,
                egui::vec2(10., 20.),
                1.,
            ),
        );
        let (camera, geometry, mesh) = {
            let target = app
                .world()
                .resource::<Viewport>()
                .targets
                .get(&egui::Id::new("panned-world"))
                .unwrap();
            (
                target.camera,
                target.geometry.as_ref().unwrap().0,
                target.geometry.as_ref().unwrap().1.clone(),
            )
        };

        submit(
            &mut app,
            scene(
                "panned-world",
                egui::vec2(400., 240.),
                1.,
                egui::vec2(-42.5, 88.25),
                1.6,
            ),
        );

        let target = app
            .world()
            .resource::<Viewport>()
            .targets
            .get(&egui::Id::new("panned-world"))
            .unwrap();
        assert_eq!(target.geometry.as_ref().unwrap().0, geometry);
        assert_eq!(target.geometry.as_ref().unwrap().1, mesh);
        assert!(app.world().get_entity(geometry).is_ok());
        let transform = app.world().get::<Transform>(camera).unwrap();
        assert!(
            transform
                .translation
                .abs_diff_eq(Vec3::new(-42.5, -88.25, 0.), 0.0001)
        );
        let Projection::Orthographic(projection) = app.world().get::<Projection>(camera).unwrap()
        else {
            panic!("world camera stays orthographic");
        };
        let bevy::camera::ScalingMode::Fixed { width, height } = projection.scaling_mode else {
            panic!("world camera retains a fixed logical extent");
        };
        assert_eq!((width, height), (250., 150.));
    }

    #[test]
    fn hidden_world_target_releases_camera_mesh_and_image() {
        let mut app = viewport_app();
        submit(
            &mut app,
            scene(
                "hidden-world",
                egui::vec2(100., 80.),
                1.,
                egui::Vec2::ZERO,
                1.,
            ),
        );
        let (camera, geometry, image) = {
            let target = app
                .world()
                .resource::<Viewport>()
                .targets
                .get(&egui::Id::new("hidden-world"))
                .unwrap();
            (
                target.camera,
                target.geometry.as_ref().unwrap().0,
                target.image.id(),
            )
        };

        let frame = |center| scene("hidden-world", egui::vec2(100., 80.), 1., center, 1.);
        for _ in 0..15 {
            submit(&mut app, frame(Points::ZERO));
        }
        assert!(!app.world().get::<Camera>(camera).unwrap().is_active);
        submit(&mut app, frame(egui::vec2(30., 40.)));
        assert!(app.world().get::<Camera>(camera).unwrap().is_active);
        app.update();

        assert!(
            !app.world()
                .resource::<Viewport>()
                .targets
                .contains_key(&egui::Id::new("hidden-world"))
        );
        assert!(app.world().get_entity(camera).is_err());
        assert!(app.world().get_entity(geometry).is_err());
        assert!(app.world().resource::<Assets<Image>>().get(image).is_none());
    }
}
