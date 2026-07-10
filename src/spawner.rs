use bevy::prelude::*;
use rand::RngExt;
use std::time::Duration;

use crate::{
    agent::{
        Agent, AgentAssets, Damping, Flee, MaxSpeed, PreSteerVelocity, Velocity, WallWeight,
        Wander, kind_for_round, random_wander_angle,
    },
    game::{GameState, StartRound, WorldBounds, difficulty_for_round},
    AppSet,
};

pub struct SpawnerPlugin;

#[derive(Resource, Default)]
struct AgentSpawner {
    active: bool,
    remaining: usize,
    interval: Timer,
    round: u32,
}

impl AgentSpawner {
    fn for_trickle(trickle_count: usize, duration_secs: f32, round: u32) -> Self {
        let interval_secs = duration_secs / trickle_count.max(1) as f32;

        Self {
            active: trickle_count > 0,
            remaining: trickle_count,
            interval: Timer::from_seconds(interval_secs.max(0.03), TimerMode::Repeating),
            round,
        }
    }
}

impl Plugin for SpawnerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AgentSpawner>();
        app.add_systems(
            Update,
            begin_round_spawn.run_if(in_state(GameState::Playing)),
        );
        app.add_systems(
            Update,
            tick_spawner
                .after(begin_round_spawn)
                .in_set(AppSet::Spatial)
                .run_if(in_state(GameState::Playing)),
        );
    }
}

fn begin_round_spawn(
    mut commands: Commands,
    mut start_events: MessageReader<StartRound>,
    mut spawner: ResMut<AgentSpawner>,
    agents: Query<Entity, With<Agent>>,
    bounds: Res<WorldBounds>,
    agent_assets: Res<AgentAssets>,
) {
    for event in start_events.read() {
        for entity in &agents {
            commands.entity(entity).despawn();
        }

        let diff = difficulty_for_round(event.round);
        let burst = ((diff.agent_count as f32) * diff.spawn_burst_fraction).floor() as usize;
        let burst = burst.min(diff.agent_count);
        let trickle = diff.agent_count - burst;

        spawn_agents(&mut commands, &agent_assets, &bounds, burst, event.round);
        *spawner = AgentSpawner::for_trickle(trickle, diff.spawn_duration_secs, event.round);
    }
}

fn tick_spawner(
    mut commands: Commands,
    time: Res<Time>,
    mut spawner: ResMut<AgentSpawner>,
    bounds: Res<WorldBounds>,
    agent_assets: Res<AgentAssets>,
) {
    if !spawner.active {
        return;
    }

    let dt = time.delta_secs().min(0.05);
    spawner.interval.tick(Duration::from_secs_f32(dt));

    if !spawner.interval.just_finished() {
        return;
    }

    spawn_agent(&mut commands, &agent_assets, &bounds, spawner.round);
    spawner.remaining -= 1;

    if spawner.remaining == 0 {
        spawner.active = false;
    }
}

fn spawn_agents(
    commands: &mut Commands,
    assets: &AgentAssets,
    bounds: &WorldBounds,
    count: usize,
    round: u32,
) {
    for _ in 0..count {
        spawn_agent(commands, assets, bounds, round);
    }
}

fn spawn_agent(commands: &mut Commands, assets: &AgentAssets, bounds: &WorldBounds, round: u32) {
    let mut rng = rand::rng();
    let kind = kind_for_round(round, &mut rng);
    let s = kind.stats();
    let pos = offscreen_position(bounds, &mut rng);

    commands.spawn((
        Agent,
        kind,
        Mesh2d(assets.mesh.clone()),
        MeshMaterial2d(assets.materials[&kind].clone()),
        Transform::from_translation(pos.extend(0.0)),
        Velocity::default(),
        PreSteerVelocity::default(),
        Flee {
            radius: s.flee_radius,
            cursor_weight: s.cursor_weight,
        },
        WallWeight(s.wall_weight),
        Wander {
            angle: random_wander_angle(&mut rng),
            strength: s.wander_strength,
        },
        MaxSpeed(s.max_speed),
        Damping(s.damping),
    ));
}

fn offscreen_position(bounds: &WorldBounds, rng: &mut impl RngExt) -> Vec2 {
    let (min, max) = playable_bounds(bounds);
    let outside = 100.0;

    match rng.random_range(0..4) {
        0 => Vec2::new(rng.random_range(min.x..max.x), max.y + outside),
        1 => Vec2::new(rng.random_range(min.x..max.x), min.y - outside),
        2 => Vec2::new(min.x - outside, rng.random_range(min.y..max.y)),
        _ => Vec2::new(max.x + outside, rng.random_range(min.y..max.y)),
    }
}

fn playable_bounds(bounds: &WorldBounds) -> (Vec2, Vec2) {
    if bounds.max.x > bounds.min.x && bounds.max.y > bounds.min.y {
        (bounds.min, bounds.max)
    } else {
        (Vec2::new(-640.0, -360.0), Vec2::new(640.0, 360.0))
    }
}
