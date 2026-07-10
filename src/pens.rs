use bevy::prelude::*;
use bevy::platform::collections::HashMap;
use rand::RngExt;

use crate::{
    AppSet,
    agent::{Agent, AgentAssets, AgentKind, Flee, PreSteerVelocity, Velocity},
    game::{AgentsBanked, GameState, RoundCleared, StartRound, WorldBounds, difficulty_for_round},
};

pub struct PenPlugin;

#[derive(Component)]
struct Pen {
    radius: f32,
    progress: f32,
    capacity: f32,
    locked: bool,
}

#[derive(Component)]
pub struct Banked {
    pen: Entity,
    orbit_radius: f32,
}

#[derive(Component)]
struct BatchBank;

impl Plugin for PenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, setup_round_pens);
        app.add_systems(OnExit(GameState::Playing), cleanup_pens);
        app.add_systems(
            Update,
            (
                draw_pen,
                batch_bank,
                orbit_banked,
                detect_round_cleared,
            )
                .in_set(AppSet::Pens),
        );
    }
}

fn pen_count_for_round(round: u32) -> usize {
    1 + round as usize / 4
}

fn setup_round_pens(
    mut commands: Commands,
    mut start_events: MessageReader<StartRound>,
    bounds: Res<WorldBounds>,
    pens: Query<Entity, With<Pen>>,
    mut pen_transforms: Query<&mut Transform, With<Pen>>,
    mut pen_data: Query<&mut Pen>,
) {
    for event in start_events.read() {
        let diff = difficulty_for_round(event.round);
        let count = pen_count_for_round(event.round);
        let positions = pen_positions(count, &bounds);

        let existing: Vec<Entity> = pens.iter().collect();

        for i in 0..count {
            if let Some(&entity) = existing.get(i) {
                if let Ok(mut pen) = pen_data.get_mut(entity) {
                    pen.progress = 0.0;
                    pen.capacity = diff.pen_capacity;
                    pen.locked = false;
                }
                if let Ok(mut transform) = pen_transforms.get_mut(entity) {
                    transform.translation = positions[i].extend(0.0);
                }
            } else {
                commands.spawn((
                    Pen {
                        radius: 120.0,
                        progress: 0.0,
                        capacity: diff.pen_capacity,
                        locked: false,
                    },
                    BatchBank,
                    Transform::from_translation(positions[i].extend(0.0)),
                ));
            }
        }

        for &entity in existing.iter().skip(count) {
            commands.entity(entity).despawn();
        }
    }
}

fn pen_positions(count: usize, bounds: &WorldBounds) -> Vec<Vec2> {
    let margin = 180.0;
    let (min, max) = playable_area(bounds, margin);
    let center = (min + max) * 0.5;
    let half = (max - min) * 0.5;

    if count == 1 {
        return vec![center];
    }

    let mut rng = rand::rng();
    (0..count)
        .map(|i| {
            let angle = std::f32::consts::TAU * i as f32 / count as f32;
            let offset = Vec2::new(angle.cos(), angle.sin()) * half * 0.55;
            let jitter = Vec2::new(
                rng.random_range(-40.0..40.0),
                rng.random_range(-40.0..40.0),
            );
            (center + offset + jitter).clamp(min, max)
        })
        .collect()
}

fn playable_area(bounds: &WorldBounds, margin: f32) -> (Vec2, Vec2) {
    let min = bounds.min + Vec2::splat(margin);
    let max = bounds.max - Vec2::splat(margin);
    if max.x > min.x && max.y > min.y {
        (min, max)
    } else {
        (Vec2::new(-500.0, -280.0), Vec2::new(500.0, 280.0))
    }
}

fn cleanup_pens(
    mut commands: Commands,
    pens: Query<Entity, With<Pen>>,
    agents: Query<Entity, With<Agent>>,
) {
    for entity in &pens {
        commands.entity(entity).despawn();
    }
    for entity in &agents {
        commands.entity(entity).despawn();
    }
}

fn draw_pen(mut gizmos: Gizmos, pens: Query<(&Transform, &Pen)>) {
    for (pen_transform, pen) in &pens {
        let center = pen_transform.translation.truncate();

        let ring_color = if pen.locked {
            Color::srgb(0.4, 0.9, 0.4)
        } else {
            Color::srgb(0.9, 0.9, 0.9)
        };
        gizmos.circle_2d(center, pen.radius, ring_color);

        let fraction = (pen.progress / pen.capacity).clamp(0.0, 1.0);
        if fraction > 0.0 {
            gizmos
                .arc_2d(
                    Isometry2d::from_translation(center),
                    fraction * std::f32::consts::TAU,
                    pen.radius,
                    Color::srgb(0.3, 0.7, 1.0),
                )
                .resolution(64);
        }
    }
}

fn batch_bank(
    mut commands: Commands,
    mut pens: Query<(Entity, &Transform, &mut Pen), With<BatchBank>>,
    free_agents: Query<(Entity, &Transform, &AgentKind), (With<Agent>, Without<Banked>)>,
    agent_assets: Res<AgentAssets>,
    mut banked_events: MessageWriter<AgentsBanked>,
) {
    let mut rng = rand::rng();

    for (pen_entity, pen_transform, mut pen) in &mut pens {
        if pen.locked {
            continue;
        }
        let center = pen_transform.translation.truncate();

        let inside: Vec<(Entity, AgentKind)> = free_agents
            .iter()
            .filter(|(_, t, _)| t.translation.truncate().distance(center) < pen.radius)
            .map(|(e, _, kind)| (e, *kind))
            .collect();

        pen.progress = inside.len() as f32;

        if pen.progress >= pen.capacity {
            pen.locked = true;

            let mut by_kind: HashMap<AgentKind, usize> = HashMap::new();
            for (_, kind) in &inside {
                *by_kind.entry(*kind).or_default() += 1;
            }

            for (kind, count) in by_kind {
                banked_events.write(AgentsBanked {
                    count,
                    pen: pen_entity,
                    kind,
                });
            }

            for (agent, _) in inside {
                let orbit_radius = pen.radius * rng.random_range(0.45..0.82);
                commands
                    .entity(agent)
                    .remove::<Flee>()
                    .remove::<PreSteerVelocity>()
                    .insert(Banked {
                        pen: pen_entity,
                        orbit_radius,
                    })
                    .insert(MeshMaterial2d(agent_assets.banked.clone()));
            }
        }
    }
}

fn orbit_banked(
    time: Res<Time>,
    pens: Query<(&Transform, &Pen), With<Pen>>,
    mut banked: Query<(&Transform, &mut Velocity, &Banked), (Without<Pen>, With<Agent>)>,
) {
    const ORBIT_STRENGTH: f32 = 220.0;
    const SPRING: f32 = 140.0;
    const MAX_SPEED: f32 = 110.0;

    let dt = time.delta_secs();

    for (transform, mut velocity, banked) in &mut banked {
        let Ok((pen_transform, pen)) = pens.get(banked.pen) else {
            continue;
        };
        let center = pen_transform.translation.truncate();
        let pos = transform.translation.truncate();

        let mut from_center = pos - center;
        if from_center.length_squared() < 1.0 {
            from_center = Vec2::X;
        }
        let dist = from_center.length();
        let dir = from_center / dist;
        let tangent = Vec2::new(-dir.y, dir.x);

        // Spring toward this agent's own ring, not one shared radius.
        let radial_error = dist - banked.orbit_radius;
        velocity.0 -= dir * SPRING * radial_error * dt;

        velocity.0 += tangent * ORBIT_STRENGTH * dt;

        // Stay inside the pen.
        if dist > pen.radius * 0.92 {
            velocity.0 -= dir * radial_error.max(0.0) * 4.0 * dt;
        }

        velocity.0 = velocity.0.clamp_length_max(MAX_SPEED);
    }
}

fn detect_round_cleared(
    pens: Query<&Pen>,
    mut events: MessageWriter<RoundCleared>,
    mut was_cleared: Local<bool>,
) {
    let all_locked = !pens.is_empty() && pens.iter().all(|p| p.locked);

    if all_locked && !*was_cleared {
        events.write(RoundCleared);
        *was_cleared = true;
    }
    if !all_locked {
        *was_cleared = false;
    }
}
