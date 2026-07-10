use bevy::{platform::collections::HashMap, prelude::*};
use rand::RngExt;
use std::f32::consts::{FRAC_PI_2, TAU};

use crate::{
    AppSet,
    cursor::CursorWorld,
    game::{GameState, WorldBounds},
    pens::Banked,
};

// --- Data definitions ---

#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AgentKind {
    Default,
    Skittish,
    Sluggish,
    Jittery,
}

pub const ALL_KINDS: [AgentKind; 4] = [
    AgentKind::Default,
    AgentKind::Skittish,
    AgentKind::Sluggish,
    AgentKind::Jittery,
];

#[derive(Clone, Copy)]
pub struct AgentStats {
    pub color: Color,
    pub flee_radius: f32,
    pub flee_strength: f32,
    pub max_speed: f32,
    pub wander_strength: f32,
    pub score_multiplier: f32,
}

impl AgentKind {
    pub fn stats(self) -> AgentStats {
        match self {
            AgentKind::Default => AgentStats {
                color: Color::srgb(0.9, 0.4, 0.4),
                flee_radius: 100.0,
                flee_strength: 3000.0,
                max_speed: 2000.0,
                wander_strength: 22.0,
                score_multiplier: 1.0,
            },
            AgentKind::Skittish => AgentStats {
                color: Color::srgb(1.0, 0.85, 0.2),
                flee_radius: 140.0,
                flee_strength: 4500.0,
                max_speed: 350.0,
                wander_strength: 15.0,
                score_multiplier: 1.5,
            },
            AgentKind::Sluggish => AgentStats {
                color: Color::srgb(0.4, 0.5, 0.9),
                flee_radius: 70.0,
                flee_strength: 1500.0,
                max_speed: 80.0,
                wander_strength: 12.0,
                score_multiplier: 0.8,
            },
            AgentKind::Jittery => AgentStats {
                color: Color::srgb(0.85, 0.3, 0.9),
                flee_radius: 90.0,
                flee_strength: 2500.0,
                max_speed: 180.0,
                wander_strength: 45.0,
                score_multiplier: 1.2,
            },
        }
    }
}

pub fn kind_for_round(round: u32, rng: &mut impl RngExt) -> AgentKind {
    let roll = rng.random_range(0..100);
    match round {
        1..=2 => AgentKind::Default,
        3..=5 => {
            if roll < 70 {
                AgentKind::Default
            } else {
                AgentKind::Skittish
            }
        }
        6..=8 => match roll {
            0..=39 => AgentKind::Default,
            40..=69 => AgentKind::Skittish,
            _ => AgentKind::Sluggish,
        },
        _ => match roll {
            0..=24 => AgentKind::Default,
            25..=49 => AgentKind::Skittish,
            50..=74 => AgentKind::Sluggish,
            _ => AgentKind::Jittery,
        },
    }
}

pub fn random_wander_angle(rng: &mut impl RngExt) -> f32 {
    rng.random_range(0.0..TAU)
}

// --- Plugin / resources ---

pub struct AgentPlugin;

#[derive(Resource, Default)]
struct SpatialHash {
    cell_size: f32,
    cells: HashMap<IVec2, Vec<(Entity, Vec2)>>,
}

#[derive(Resource, Default)]
pub struct AgentAssets {
    pub mesh: Handle<Mesh>,
    pub materials: HashMap<AgentKind, Handle<ColorMaterial>>,
    pub banked: Handle<ColorMaterial>,
}

impl SpatialHash {
    fn cell_of(&self, pos: Vec2) -> IVec2 {
        (pos / self.cell_size).floor().as_ivec2()
    }
}

#[derive(Component)]
pub struct Flee {
    pub radius: f32,
    pub strength: f32,
}

#[derive(Component)]
pub struct Wander {
    pub angle: f32,
    pub strength: f32,
}

#[derive(Component)]
pub struct MaxSpeed(pub f32);

#[derive(Component)]
pub struct Agent;

#[derive(Component, Default)]
pub struct Velocity(pub Vec2);

/// Velocity at the start of the steering step — used to cap total per-frame change.
#[derive(Component, Default)]
pub(crate) struct PreSteerVelocity(pub Vec2);

// Per-force acceleration caps (units/s²). Each force clamps its own Δv to cap * dt.
const FLEE_MAX_ACCEL: f32 = 6000.0;
const WALL_MAX_ACCEL: f32 = 2500.0;
const SEPARATION_MAX_ACCEL: f32 = 2000.0;
const COHESION_MAX_ACCEL: f32 = 400.0;
const WANDER_MAX_ACCEL: f32 = 350.0;
const MAX_TOTAL_ACCEL: f32 = 8000.0;

const CURSOR_PLATEAU_FRACTION: f32 = 0.35;

const SEPARATION_SATURATION: f32 = 2.5;

impl Plugin for AgentPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(SpatialHash {
            cell_size: 30.0,
            cells: HashMap::default(),
        });
        app.insert_resource(AgentAssets::default());
        app.add_systems(OnEnter(GameState::Playing), setup_agent_assets);
        app.add_systems(
            Update,
            (
                (build_spatial_hash).in_set(AppSet::Spatial),
                (
                    snapshot_pre_steer_velocity,
                    flee,
                    wall_bounce,
                    separation,
                    cohesion,
                    wander,
                )
                    .chain()
                    .in_set(AppSet::Steer),
                (move_agents, face_travel_direction).in_set(AppSet::Integrate),
            ),
        );
    }
}

fn setup_agent_assets(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut agent_assets: ResMut<AgentAssets>,
) {
    agent_assets.mesh = meshes.add(RegularPolygon::new(5.0, 3));
    agent_assets.banked = materials.add(Color::srgb(0.3, 0.8, 0.4));

    agent_assets.materials.clear();
    for &kind in &ALL_KINDS {
        let color = kind.stats().color;
        agent_assets
            .materials
            .insert(kind, materials.add(color));
    }
}

// --- Spatial ---

fn build_spatial_hash(
    agents: Query<(Entity, &Transform), With<Agent>>,
    mut hash: ResMut<SpatialHash>,
) {
    hash.cells.clear();
    for (entity, transform) in &agents {
        let pos = transform.translation.truncate();
        let cell = hash.cell_of(pos);
        hash.cells.entry(cell).or_default().push((entity, pos));
    }
}

// --- Steering ---

fn apply_force(delta: &mut Vec2, force: Vec2, max_accel: f32, dt: f32) {
    let change = (force * dt).clamp_length_max(max_accel * dt);
    *delta += change;
}

fn snapshot_pre_steer_velocity(
    mut agents: Query<(&Velocity, &mut PreSteerVelocity), (With<Agent>, Without<Banked>)>,
) {
    for (velocity, mut pre) in &mut agents {
        pre.0 = velocity.0;
    }
}

fn flee(
    cursor: Res<CursorWorld>,
    time: Res<Time>,
    mut agents: Query<(&Transform, &Flee, &mut Velocity), (With<Flee>, Without<Banked>)>,
) {
    let Some(cursor_position) = cursor.cursor_pos else {
        return;
    };

    let dt = time.delta_secs();

    for (transform, flee, mut velocity) in &mut agents {
        let agent_pos = transform.translation.truncate();
        let away = agent_pos - cursor_position;
        let distance = away.length();

        if distance < flee.radius {
            let inner = flee.radius * CURSOR_PLATEAU_FRACTION;
            let scale = cursor_falloff(distance, flee.radius, inner);
            let force = away.normalize_or_zero() * flee.strength * scale;
            apply_force(&mut velocity.0, force, FLEE_MAX_ACCEL, dt);
        }
    }
}

fn wall_bounce(
    world_bounds: Res<WorldBounds>,
    time: Res<Time>,
    mut agents: Query<(&Transform, &mut Velocity), (With<Agent>, Without<Banked>)>,
) {
    const MARGIN: f32 = 60.0;
    const K: f32 = 50.0;
    const C: f32 = 3.0;

    let dt = time.delta_secs();

    for (transform, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();
        let vel = velocity.0;
        let mut force = Vec2::ZERO;

        let pen = pos.x - (world_bounds.max.x - MARGIN);
        if pen > 0.0 {
            force.x -= K * pen;
            force.x -= C * vel.x.max(0.0);
        }

        let pen = (world_bounds.min.x + MARGIN) - pos.x;
        if pen > 0.0 {
            force.x += K * pen;
            force.x -= C * vel.x.min(0.0);
        }

        let pen = pos.y - (world_bounds.max.y - MARGIN);
        if pen > 0.0 {
            force.y -= K * pen;
            force.y -= C * vel.y.max(0.0);
        }

        let pen = (world_bounds.min.y + MARGIN) - pos.y;
        if pen > 0.0 {
            force.y += K * pen;
            force.y -= C * vel.y.min(0.0);
        }

        apply_force(&mut velocity.0, force, WALL_MAX_ACCEL, dt);
    }
}

fn separation(
    hash: Res<SpatialHash>,
    time: Res<Time>,
    mut agents: Query<(Entity, &Transform, &mut Velocity), With<Agent>>,
) {
    const RADIUS: f32 = 9.0;
    const STRENGTH: f32 = 150.0;

    let dt = time.delta_secs();

    for (entity, transform, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();
        let center = hash.cell_of(pos);
        let mut push = Vec2::ZERO;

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
                    let away = pos - other_pos;
                    let dist = away.length();
                    if dist > 0.0 && dist < RADIUS {
                        push += away.normalize_or_zero() * (1.0 - dist / RADIUS);
                    }
                }
            }
        }

        // Saturate so packed clusters squish instead of exploding outward.
        if push.length_squared() > 0.0 {
            push = push.clamp_length_max(SEPARATION_SATURATION);
        }

        apply_force(
            &mut velocity.0,
            push * STRENGTH,
            SEPARATION_MAX_ACCEL,
            dt,
        );
    }
}

fn cohesion(
    hash: Res<SpatialHash>,
    time: Res<Time>,
    mut agents: Query<(Entity, &Transform, &mut Velocity), (With<Agent>, Without<Banked>)>,
) {
    const RADIUS: f32 = 20.0;
    const STRENGTH: f32 = 28.0;

    for (entity, transform, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();
        let center = hash.cell_of(pos);

        let mut neighbor_sum = Vec2::ZERO;
        let mut neighbor_count = 0;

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
                        neighbor_sum += other_pos;
                        neighbor_count += 1;
                    }
                }
            }
        }

        if neighbor_count > 0 {
            let average = neighbor_sum / neighbor_count as f32;
            let toward_flock = (average - pos).normalize_or_zero();
            apply_force(
                &mut velocity.0,
                toward_flock * STRENGTH,
                COHESION_MAX_ACCEL,
                time.delta_secs(),
            );
        }
    }
}

fn wander(
    mut agents: Query<(&Transform, &mut Wander, &mut Velocity), (With<Agent>, Without<Banked>)>,
    bounds: Res<WorldBounds>,
    time: Res<Time>,
) {
    const TURN_SPEED: f32 = 7.0;
    const EDGE_ZONE: f32 = 150.0;
    const STEER_RATE: f32 = 4.0;

    let center = (bounds.min + bounds.max) * 0.5;
    let mut rng = rand::rng();
    let dt = time.delta_secs();

    for (transform, mut wander, mut velocity) in &mut agents {
        let pos = transform.translation.truncate();

        wander.angle += rng.random_range(-1.0..1.0) * TURN_SPEED * dt;

        let dist_to_edge = edge_proximity(pos, &bounds);
        let edge_factor = (1.0 - dist_to_edge / EDGE_ZONE).clamp(0.0, 1.0);

        if edge_factor > 0.0 {
            let toward_center = (center - pos).to_angle();
            wander.angle = rotate_toward(
                wander.angle,
                toward_center,
                STEER_RATE * edge_factor * dt,
            );
        }

        let dir = Vec2::from_angle(wander.angle);
        apply_force(
            &mut velocity.0,
            dir * wander.strength,
            WANDER_MAX_ACCEL,
            dt,
        );
    }
}

// --- Integrate ---

fn move_agents(
    mut free: Query<
        (
            &mut Transform,
            &mut Velocity,
            &MaxSpeed,
            &PreSteerVelocity,
        ),
        (With<Agent>, Without<Banked>),
    >,
    mut banked: Query<(&mut Transform, &mut Velocity), (With<Agent>, With<Banked>)>,
    time: Res<Time>,
) {
    const DAMPING_PER_SECOND: f32 = 0.2;
    const BANKED_DAMPING: f32 = 0.92;
    let dt = time.delta_secs();
    let free_factor = DAMPING_PER_SECOND.powf(dt);
    let banked_factor = BANKED_DAMPING.powf(dt);
    let max_total_delta = MAX_TOTAL_ACCEL * dt;

    for (mut transform, mut velocity, max_speed, pre_steer) in &mut free {
        let total_delta = velocity.0 - pre_steer.0;
        velocity.0 = pre_steer.0 + total_delta.clamp_length_max(max_total_delta);
        velocity.0 = velocity.0.clamp_length_max(max_speed.0);
        transform.translation += velocity.0.extend(0.0) * dt;
        velocity.0 *= free_factor;
    }

    for (mut transform, mut velocity) in &mut banked {
        transform.translation += velocity.0.extend(0.0) * dt;
        velocity.0 *= banked_factor;
    }
}

fn face_travel_direction(mut agents: Query<(&mut Transform, &Velocity)>) {
    const MIN_SPEED: f32 = 1.0;

    for (mut transform, velocity) in &mut agents {
        if velocity.0.length() > MIN_SPEED {
            let angle = velocity.0.to_angle();
            transform.rotation = Quat::from_rotation_z(angle - FRAC_PI_2);
        }
    }
}

// --- Helpers ---

/// Full strength inside `inner`, zero at `outer`, smooth quadratic ease between.
fn cursor_falloff(distance: f32, outer: f32, inner: f32) -> f32 {
    if distance >= outer {
        return 0.0;
    }
    if distance <= inner {
        return 1.0;
    }
    let t = ((distance - inner) / (outer - inner)).clamp(0.0, 1.0);
    1.0 - t * t
}

fn edge_proximity(pos: Vec2, bounds: &WorldBounds) -> f32 {
    let left = pos.x - bounds.min.x;
    let right = bounds.max.x - pos.x;
    let bottom = pos.y - bounds.min.y;
    let top = bounds.max.y - pos.y;
    left.min(right).min(bottom).min(top)
}

fn rotate_toward(current: f32, target: f32, max_step: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let diff = (target - current + PI).rem_euclid(TAU) - PI;
    current + diff.clamp(-max_step, max_step)
}
