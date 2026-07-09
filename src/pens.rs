use bevy::prelude::*;

use crate::{
    AppSet,
    agent::{Agent, AgentAssets, Flee, Velocity},
    game::AgentsBanked,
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
}

#[derive(Component)]
struct BatchBank;

impl Plugin for PenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, temp_setup);
        app.add_systems(
            Update,
            (draw_pen, batch_bank, orbit_banked).in_set(AppSet::Pens),
        );
    }
}

fn temp_setup(mut commands: Commands) {
    commands.spawn((
        Pen {
            radius: 120.0,
            progress: 0.0,
            capacity: 200.0,
            locked: false,
        },
        BatchBank,
        Transform::from_translation(Vec3::new(200.0, 0.0, 0.0)), // put it somewhere visible
    ));
}

fn draw_pen(mut gizmos: Gizmos, pens: Query<(&Transform, &Pen)>) {
    for (pen_transform, pen) in &pens {
        let center = pen_transform.translation.truncate();

        // the pen boundary
        let ring_color = if pen.locked {
            Color::srgb(0.4, 0.9, 0.4) // green when full/locked
        } else {
            Color::srgb(0.9, 0.9, 0.9) // white while accepting
        };
        gizmos.circle_2d(center, pen.radius, ring_color);

        // progress as a filling arc around the ring
        let fraction = (pen.progress / pen.capacity).clamp(0.0, 1.0);
        if fraction > 0.0 {
            gizmos
                .arc_2d(
                    Isometry2d::from_translation(center),
                    fraction * std::f32::consts::TAU, // full circle × how full
                    pen.radius,
                    Color::srgb(0.3, 0.7, 1.0), // blue progress
                )
                .resolution(64);
        }
    }
}

fn batch_bank(
    mut commands: Commands,
    mut pens: Query<(Entity, &Transform, &mut Pen), With<BatchBank>>,
    free_agents: Query<(Entity, &Transform), (With<Agent>, Without<Banked>)>,
    agent_assets: Res<AgentAssets>,
    mut banked_events: MessageWriter<AgentsBanked>,
) {
    for (pen_entity, pen_transform, mut pen) in &mut pens {
        if pen.locked {
            continue;
        }
        let center = pen_transform.translation.truncate();

        // who is inside RIGHT NOW (instantaneous, not accumulated)
        let inside: Vec<Entity> = free_agents
            .iter()
            .filter(|(_, t)| t.translation.truncate().distance(center) < pen.radius)
            .map(|(e, _)| e)
            .collect();

        // live meter: current occupancy vs the threshold needed to trigger
        pen.progress = inside.len() as f32;

        // threshold met? bank EVERYONE inside at once, then lock.
        if pen.progress >= pen.capacity {
            pen.locked = true;
            banked_events.write(AgentsBanked {
                count: inside.len(),
                pen: pen_entity,
            });
            for agent in inside {
                commands
                    .entity(agent)
                    .remove::<Flee>()
                    .insert(Banked { pen: pen_entity })
                    .insert(MeshMaterial2d(agent_assets.banked.clone()));
            }
        }
    }
}

fn orbit_banked(
    time: Res<Time>,
    pens: Query<&Transform, With<Pen>>,
    mut banked: Query<(&Transform, &mut Velocity, &Banked), Without<Pen>>,
) {
    const ORBIT_STRENGTH: f32 = 300.0;
    const PULL_STRENGTH: f32 = 200.0; // keeps them near the ring, not drifting off

    for (transform, mut velocity, banked) in &mut banked {
        let Ok(pen_transform) = pens.get(banked.pen) else {
            continue; // pen gone — the .get() Result you know
        };
        let center = pen_transform.translation.truncate();
        let pos = transform.translation.truncate();

        let from_center = pos - center;
        // tangential: rotate the radial vector 90° -> pushes them AROUND the center
        let tangent = Vec2::new(-from_center.y, from_center.x).normalize_or_zero();
        velocity.0 += tangent * ORBIT_STRENGTH * time.delta_secs();

        // gentle inward pull so they hold a ring instead of spiraling outward
        velocity.0 -= from_center.normalize_or_zero() * PULL_STRENGTH * time.delta_secs();
    }
}
