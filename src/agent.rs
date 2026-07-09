use bevy::{platform::collections::HashMap, prelude::*};
use rand::RngExt;
use std::f32::consts::{FRAC_PI_2, TAU};

use crate::{
    AppSet,
    cursor::CursorWorld,
    game::{GameState, WorldBounds},
    pens::Banked,
};

pub struct AgentPlugin;

#[derive(Resource, Default)]
struct SpatialHash {
    cell_size: f32,
    cells: HashMap<IVec2, Vec<(Entity, Vec2)>>,
}

#[derive(Resource, Default)]
pub struct AgentAssets {
    mesh: Handle<Mesh>,
    normal: Handle<ColorMaterial>,
    pub banked: Handle<ColorMaterial>,
}

impl SpatialHash {
    fn cell_of(&self, pos: Vec2) -> IVec2 {
        (pos / self.cell_size).floor().as_ivec2()
    }
}

#[derive(Component)]
pub struct Flee {
    flee_radius: f32,
}

#[derive(Component)]
struct Wander {
    angle: f32,
}

impl Default for Wander {
    fn default() -> Self {
        let mut rng = rand::rng();
        let rand_angle = rng.random_range(0.0..TAU);
        Self { angle: rand_angle }
    }
}

#[derive(Component)]
pub struct Agent;

#[derive(Component, Default)]
pub struct Velocity(pub Vec2);

impl Plugin for AgentPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(SpatialHash {
            cell_size: 30.0,
            cells: HashMap::default(),
        });
        app.insert_resource(AgentAssets::default());
        app.add_systems(OnEnter(GameState::Playing), spawn_agents);
        app.add_systems(
            Update,
            (
                (build_spatial_hash).in_set(AppSet::Spatial),
                (flee, wall_bounce, separation, cohesion, wander).in_set(AppSet::Steer),
                (move_agents, face_travel_direction).in_set(AppSet::Integrate),
            ),
        );
    }
}

fn spawn_agents(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut agent_assets: ResMut<AgentAssets>,
) {
    let mesh = meshes.add(RegularPolygon::new(5.0, 3));
    let material = materials.add(Color::srgb(0.9, 0.4, 0.4));
    let banked_material = materials.add(Color::srgb(0.3, 0.8, 0.4));

    agent_assets.mesh = mesh;
    agent_assets.normal = material;
    agent_assets.banked = banked_material;

    const COUNT: usize = 3000;
    const SPREAD: f32 = 500.0; // half-width of the spawn box, in world units

    let mut rng = rand::rng();
    for _ in 0..COUNT {
        let x = rng.random_range(-SPREAD..SPREAD);
        let y = rng.random_range(-SPREAD..SPREAD);
        commands.spawn((
            Agent,
            Mesh2d(agent_assets.mesh.clone()), // clone the HANDLE — all share one mesh
            MeshMaterial2d(agent_assets.normal.clone()), // same, one material
            Transform::from_translation(Vec3::new(x, y, 0.0)),
            Velocity::default(),
            Flee { flee_radius: 150.0 },
            Wander::default(),
        ));
    }
}

//Spatial

fn build_spatial_hash(
    agents: Query<(Entity, &Transform), With<Agent>>,
    mut hash: ResMut<SpatialHash>,
) {
    hash.cells.clear(); // wipe last frame
    for (entity, transform) in &agents {
        let pos = transform.translation.truncate();
        let cell = hash.cell_of(pos);
        hash.cells.entry(cell).or_default().push((entity, pos));
    }
}

// Steering
fn flee(
    cursor: Res<CursorWorld>,
    time: Res<Time>,
    mut agents: Query<(&Transform, &mut Velocity), With<Flee>>,
) {
    let Some(cursor_position) = cursor.cursor_pos else {
        return;
    };

    // Hardcoded for now — these become fields on Flee once it's not empty.
    const FLEE_RADIUS: f32 = 100.0;
    const FLEE_STRENGTH: f32 = 3000.0;

    for (transform, mut velocity) in &mut agents {
        let agent_pos = transform.translation.truncate(); // Vec3 -> Vec2, drops z
        let away = agent_pos - cursor_position; // points AWAY from cursor
        let distance = away.length();

        if distance < FLEE_RADIUS {
            // Falloff: full strength when cursor is on top of it, zero at the radius edge.
            let t = distance / FLEE_RADIUS;
            let scale = 1.0 - t * t;
            let force = away.normalize_or_zero() * FLEE_STRENGTH * scale;
            velocity.0 += force * time.delta_secs(); // accumulate, don't assign
        }
    }
}

fn wall_bounce(
    world_bounds: Res<WorldBounds>,
    time: Res<Time>,
    mut agents: Query<(&Transform, &mut Velocity)>,
) {
    const MARGIN: f32 = 60.0; // force zone starts this far inside each edge
    const K: f32 = 50.0; // spring strength
    const C: f32 = 3.0; // outward-velocity damping (anti-slingshot)

    for (transform, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();
        let vel = velocity.0;
        let mut force = Vec2::ZERO;

        // RIGHT edge — outward is +x
        let pen = pos.x - (world_bounds.max.x - MARGIN);
        if pen > 0.0 {
            force.x -= K * pen; // spring pushes left
            force.x -= C * vel.x.max(0.0); // damp only rightward (outward) motion
        }

        // LEFT edge — outward is -x
        let pen = (world_bounds.min.x + MARGIN) - pos.x;
        if pen > 0.0 {
            force.x += K * pen; // spring pushes right
            force.x -= C * vel.x.min(0.0); // vel.x<0 here, so -C*(neg) = +x push
        }

        // TOP edge — outward is +y
        let pen = pos.y - (world_bounds.max.y - MARGIN);
        if pen > 0.0 {
            force.y -= K * pen;
            force.y -= C * vel.y.max(0.0);
        }

        // BOTTOM edge — outward is -y
        let pen = (world_bounds.min.y + MARGIN) - pos.y;
        if pen > 0.0 {
            force.y += K * pen;
            force.y -= C * vel.y.min(0.0);
        }

        velocity.0 += force * time.delta_secs();
    }
}

fn separation(
    hash: Res<SpatialHash>,
    time: Res<Time>,
    mut agents: Query<(Entity, &Transform, &mut Velocity), With<Agent>>,
) {
    const RADIUS: f32 = 9.0; // start pushing when closer than this
    const STRENGTH: f32 = 150.0;

    for (entity, transform, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();
        let center = hash.cell_of(pos);
        let mut push = Vec2::ZERO;

        // walk this cell + the 8 surrounding cells
        for dx in -1..=1 {
            for dy in -1..=1 {
                let cell = center + IVec2::new(dx, dy);
                let Some(bucket) = hash.cells.get(&cell) else {
                    continue;
                };
                for &(other, other_pos) in bucket {
                    if other == entity {
                        continue;
                    } // don't flee yourself
                    let away = pos - other_pos;
                    let dist = away.length();
                    if dist > 0.0 && dist < RADIUS {
                        // closer = stronger: weight by how far inside the radius
                        push += away.normalize_or_zero() * (1.0 - dist / RADIUS);
                    }
                }
            }
        }
        velocity.0 += push * STRENGTH * time.delta_secs();
    }
}

fn cohesion(
    hash: Res<SpatialHash>,
    time: Res<Time>,
    mut agents: Query<(Entity, &Transform, &mut Velocity), (With<Agent>, Without<Banked>)>,
) {
    const RADIUS: f32 = 20.0; // look for neighbors within this range (bigger than separation!)
    const STRENGTH: f32 = 28.0; // gentle — must be weaker than flee, comparable-ish to wander

    for (entity, transform, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();
        let center = hash.cell_of(pos);

        let mut neighbor_sum = Vec2::ZERO;
        let mut neighbor_count = 0;

        // same 3x3 cell sweep as separation
        for dx in -1..=1 {
            for dy in -1..=1 {
                let cell = center + IVec2::new(dx, dy);
                let Some(bucket) = hash.cells.get(&cell) else {
                    continue;
                };
                for &(other, other_pos) in bucket {
                    if other == entity {
                        continue;
                    }
                    if pos.distance(other_pos) < RADIUS {
                        neighbor_sum += other_pos; // accumulate neighbor POSITIONS
                        neighbor_count += 1;
                    }
                }
            }
        }

        // steer toward the average neighbor position (the local flock center)
        if neighbor_count > 0 {
            let average = neighbor_sum / neighbor_count as f32;
            let toward_flock = (average - pos).normalize_or_zero();
            velocity.0 += toward_flock * STRENGTH * time.delta_secs();
        }
    }
}

fn wander(
    mut agents: Query<(&Transform, &mut Wander, &mut Velocity), With<Agent>>,
    bounds: Res<WorldBounds>,
    time: Res<Time>,
) {
    const TURN_SPEED: f32 = 7.0;
    const STRENGTH: f32 = 22.0;
    const EDGE_ZONE: f32 = 150.0; // how far from a wall the center-steering starts
    const STEER_RATE: f32 = 4.0; // how strongly the angle bends toward center near edges

    let center = (bounds.min + bounds.max) * 0.5;
    let mut rng = rand::rng();

    for (transform, mut wander, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();

        // 1. usual random drift of the persistent angle
        wander.angle += rng.random_range(-1.0..1.0) * TURN_SPEED * time.delta_secs();

        // 2. how close to ANY wall? 0 = safe interior, 1 = at the edge
        let dist_to_edge = edge_proximity(pos, &bounds); // you write this — see below
        let edge_factor = (1.0 - dist_to_edge / EDGE_ZONE).clamp(0.0, 1.0);

        // 3. if near an edge, bend the wander angle toward center, scaled by closeness
        if edge_factor > 0.0 {
            let toward_center = (center - pos).to_angle();
            wander.angle = rotate_toward(
                wander.angle,
                toward_center,
                STEER_RATE * edge_factor * time.delta_secs(),
            ); // you write this too
        }

        let dir = Vec2::from_angle(wander.angle);
        velocity.0 += dir * STRENGTH * time.delta_secs();
    }
}

// Integrate
fn move_agents(mut agents: Query<(&mut Transform, &mut Velocity)>, time: Res<Time>) {
    const DAMPING_PER_SECOND: f32 = 0.2; // fraction RETAINED per second — tune
    let factor = DAMPING_PER_SECOND.powf(time.delta_secs());

    for (mut transform, mut velocity) in &mut agents {
        // apply motion (delta-scaled, like your player movement)
        transform.translation += velocity.0.extend(0.0) * time.delta_secs();
        // bleed off speed so nothing runs away and idle agents drift to a stop
        velocity.0 *= factor;
    }
}

fn face_travel_direction(mut agents: Query<(&mut Transform, &Velocity)>) {
    const MIN_SPEED: f32 = 1.0; // below this, don't reorient

    for (mut transform, velocity) in &mut agents {
        if velocity.0.length() > MIN_SPEED {
            let angle = velocity.0.to_angle(); // Vec2 -> angle in radians
            transform.rotation = Quat::from_rotation_z(angle - FRAC_PI_2);
        }
    }
}

//Helper functions

/// Distance from `pos` to the nearest of the four arena walls.
/// Large in the interior, approaches 0 at any edge.
fn edge_proximity(pos: Vec2, bounds: &WorldBounds) -> f32 {
    let left = pos.x - bounds.min.x;
    let right = bounds.max.x - pos.x;
    let bottom = pos.y - bounds.min.y;
    let top = bounds.max.y - pos.y;
    left.min(right).min(bottom).min(top)
}

/// Rotate `current` angle toward `target` angle by at most `max_step` radians,
/// always taking the SHORT way around the circle.
fn rotate_toward(current: f32, target: f32, max_step: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    // shortest signed angular difference, normalized into -PI..=PI
    let diff = (target - current + PI).rem_euclid(TAU) - PI;
    // step toward it, but never overshoot
    current + diff.clamp(-max_step, max_step)
}
