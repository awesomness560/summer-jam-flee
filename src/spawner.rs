use bevy::prelude::*;
use rand::RngExt;
use std::time::Duration;

use crate::{
    agent::{
        Agent, AgentAssets, AgentKind, Damping, Flee, MaxSpeed, PreSteerVelocity, Velocity,
        WallWeight, Wander, random_wander_angle,
    },
    game::{ActivePopulation, GameState, StartRound, WorldBounds, difficulty_for_round},
    AppSet,
};

pub struct SpawnerPlugin;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WallSide {
    Top,
    Bottom,
    Left,
    Right,
}

/// One-way doorway in a wall. Color = the type it emits (telegraph).
#[derive(Component)]
struct Door {
    side: WallSide,
    /// 0..1 position along the wall.
    along: f32,
    half_width: f32,
    kind: AgentKind,
}

#[derive(Resource)]
struct PopulationSpawner {
    active: bool,
    round: u32,
    spawn_cooldown: Timer,
    /// Accrues spawn budget from max_spawn_rate * dt.
    spawn_credit: f32,
}

impl Default for PopulationSpawner {
    fn default() -> Self {
        Self {
            active: false,
            round: 1,
            spawn_cooldown: Timer::from_seconds(0.06, TimerMode::Repeating),
            spawn_credit: 0.0,
        }
    }
}

impl Plugin for SpawnerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PopulationSpawner>();
        app.add_systems(
            Update,
            begin_round_spawn.run_if(in_state(GameState::Playing)),
        );
        app.add_systems(
            Update,
            (draw_doors, tick_population_spawner)
                .after(begin_round_spawn)
                .in_set(AppSet::Spatial)
                .run_if(in_state(GameState::Playing)),
        );
        app.add_systems(OnExit(GameState::Playing), cleanup_doors);
    }
}

fn begin_round_spawn(
    mut commands: Commands,
    mut start_events: MessageReader<StartRound>,
    mut spawner: ResMut<PopulationSpawner>,
    agents: Query<Entity, With<Agent>>,
    doors: Query<Entity, With<Door>>,
    bounds: Res<WorldBounds>,
    agent_assets: Res<AgentAssets>,
) {
    for event in start_events.read() {
        for entity in &agents {
            commands.entity(entity).despawn();
        }
        for entity in &doors {
            commands.entity(entity).despawn();
        }

        let diff = difficulty_for_round(event.round);
        let specs = door_specs(event.round);
        spawn_doors(&mut commands, &specs);

        // Seed a large initial wave so the room fills fast.
        let seed = (diff.target_population * 2 / 3).max(40);
        spawn_seed(&mut commands, &agent_assets, &bounds, seed, &specs);

        *spawner = PopulationSpawner {
            active: true,
            round: event.round,
            spawn_cooldown: Timer::from_seconds(0.06, TimerMode::Repeating),
            spawn_credit: 0.0,
        };
    }
}

fn door_specs(round: u32) -> Vec<(WallSide, f32, f32, AgentKind)> {
    let mut doors = vec![
        (WallSide::Left, 0.35, 40.0, AgentKind::Basic),
        (WallSide::Right, 0.65, 40.0, AgentKind::Basic),
    ];

    if round >= 3 {
        doors.push((WallSide::Top, 0.4, 35.0, AgentKind::Skittish));
    }
    if round >= 5 {
        doors.push((WallSide::Bottom, 0.3, 40.0, AgentKind::Flock));
    }
    if round >= 6 {
        doors.push((WallSide::Bottom, 0.7, 35.0, AgentKind::Anchor));
    }
    if round >= 8 {
        doors.push((WallSide::Left, 0.7, 35.0, AgentKind::Contagious));
    }
    if round >= 10 {
        doors.push((WallSide::Top, 0.75, 30.0, AgentKind::Contagious));
        doors[1].3 = AgentKind::Flock;
    }

    doors
}

fn spawn_doors(commands: &mut Commands, specs: &[(WallSide, f32, f32, AgentKind)]) {
    for &(side, along, half_width, kind) in specs {
        commands.spawn(Door {
            side,
            along,
            half_width,
            kind,
        });
    }
}

fn cleanup_doors(mut commands: Commands, doors: Query<Entity, With<Door>>) {
    for entity in &doors {
        commands.entity(entity).despawn();
    }
}

fn tick_population_spawner(
    mut commands: Commands,
    time: Res<Time>,
    mut spawner: ResMut<PopulationSpawner>,
    pop: Res<ActivePopulation>,
    bounds: Res<WorldBounds>,
    agent_assets: Res<AgentAssets>,
    doors: Query<&Door>,
) {
    if !spawner.active {
        return;
    }

    let diff = difficulty_for_round(spawner.round);
    let dt = time.delta_secs().min(0.05);

    spawner.spawn_credit += diff.max_spawn_rate * dt;
    spawner.spawn_cooldown.tick(Duration::from_secs_f32(dt));

    if !spawner.spawn_cooldown.just_finished() {
        return;
    }

    if pop.0 >= diff.target_population {
        spawner.spawn_credit = spawner.spawn_credit.min(1.0);
        return;
    }

    let can_spawn = spawner.spawn_credit.floor() as usize;
    if can_spawn == 0 {
        return;
    }

    let deficit = diff.target_population - pop.0;
    let count = can_spawn.min(deficit).min(12);

    let door_list: Vec<&Door> = doors.iter().collect();
    if door_list.is_empty() || count == 0 {
        return;
    }

    let mut rng = rand::rng();
    for _ in 0..count {
        let door = door_list[rng.random_range(0..door_list.len())];
        spawn_agent_at_door(&mut commands, &agent_assets, &bounds, door, &mut rng);
    }
    spawner.spawn_credit -= count as f32;
}

fn spawn_seed(
    commands: &mut Commands,
    assets: &AgentAssets,
    bounds: &WorldBounds,
    count: usize,
    specs: &[(WallSide, f32, f32, AgentKind)],
) {
    if specs.is_empty() {
        return;
    }
    let mut rng = rand::rng();
    for _ in 0..count {
        let (side, along, half_width, kind) = specs[rng.random_range(0..specs.len())];
        let door = Door {
            side,
            along,
            half_width,
            kind,
        };
        spawn_agent_at_door(commands, assets, bounds, &door, &mut rng);
    }
}

fn spawn_agent_at_door(
    commands: &mut Commands,
    assets: &AgentAssets,
    bounds: &WorldBounds,
    door: &Door,
    rng: &mut impl RngExt,
) {
    let kind = door.kind;
    let s = kind.stats();
    let pos = door_spawn_position(bounds, door, rng);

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
            angle: random_wander_angle(rng),
            strength: s.wander_strength,
        },
        MaxSpeed(s.max_speed),
        Damping(s.damping),
    ));
}

fn door_spawn_position(bounds: &WorldBounds, door: &Door, rng: &mut impl RngExt) -> Vec2 {
    let (min, max) = playable_bounds(bounds);
    let outside = 30.0;
    let jitter = rng.random_range(-door.half_width..door.half_width);

    match door.side {
        WallSide::Top => {
            let x = lerp(min.x, max.x, door.along) + jitter;
            Vec2::new(x, max.y + outside)
        }
        WallSide::Bottom => {
            let x = lerp(min.x, max.x, door.along) + jitter;
            Vec2::new(x, min.y - outside)
        }
        WallSide::Left => {
            let y = lerp(min.y, max.y, door.along) + jitter;
            Vec2::new(min.x - outside, y)
        }
        WallSide::Right => {
            let y = lerp(min.y, max.y, door.along) + jitter;
            Vec2::new(max.x + outside, y)
        }
    }
}

fn draw_doors(mut gizmos: Gizmos, doors: Query<&Door>, bounds: Res<WorldBounds>) {
    let (min, max) = playable_bounds(&bounds);

    for door in &doors {
        let color = door.kind.stats().color;
        let (a, b) = door_segment(min, max, door);
        gizmos.line_2d(a, b, color);
        let mid = (a + b) * 0.5;
        let inward = match door.side {
            WallSide::Top => Vec2::NEG_Y * 18.0,
            WallSide::Bottom => Vec2::Y * 18.0,
            WallSide::Left => Vec2::X * 18.0,
            WallSide::Right => Vec2::NEG_X * 18.0,
        };
        gizmos.line_2d(mid, mid + inward, color);
    }
}

fn door_segment(min: Vec2, max: Vec2, door: &Door) -> (Vec2, Vec2) {
    match door.side {
        WallSide::Top => {
            let x = lerp(min.x, max.x, door.along);
            (
                Vec2::new(x - door.half_width, max.y),
                Vec2::new(x + door.half_width, max.y),
            )
        }
        WallSide::Bottom => {
            let x = lerp(min.x, max.x, door.along);
            (
                Vec2::new(x - door.half_width, min.y),
                Vec2::new(x + door.half_width, min.y),
            )
        }
        WallSide::Left => {
            let y = lerp(min.y, max.y, door.along);
            (
                Vec2::new(min.x, y - door.half_width),
                Vec2::new(min.x, y + door.half_width),
            )
        }
        WallSide::Right => {
            let y = lerp(min.y, max.y, door.along);
            (
                Vec2::new(max.x, y - door.half_width),
                Vec2::new(max.x, y + door.half_width),
            )
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn playable_bounds(bounds: &WorldBounds) -> (Vec2, Vec2) {
    if bounds.max.x > bounds.min.x && bounds.max.y > bounds.min.y {
        (bounds.min, bounds.max)
    } else {
        (Vec2::new(-640.0, -360.0), Vec2::new(640.0, 360.0))
    }
}
