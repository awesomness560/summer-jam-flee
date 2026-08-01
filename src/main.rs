use bevy::camera::ScalingMode;
use bevy::prelude::*;

mod agent;
mod cursor;
mod game;
mod pens;
mod roller;
mod spawner;
mod ui;

use agent::AgentPlugin;
use cursor::CursorPlugin;
use game::GamePlugin;
use pens::PenPlugin;
use roller::RollerPlugin;
use spawner::SpawnerPlugin;
use ui::UiPlugin;

use crate::game::GameState;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum AppSet {
    Input,
    Spatial,
    Steer,
    Integrate,
    Pens,
}

fn main() {
    App::new()
        .configure_sets(
            Update,
            (
                AppSet::Input,
                AppSet::Spatial,
                AppSet::Steer,
                AppSet::Integrate,
                AppSet::Pens,
            )
                .chain()
                .run_if(in_state(GameState::Playing)),
        )
        .add_plugins((
            DefaultPlugins,
            CursorPlugin,
            AgentPlugin,
            GamePlugin,
            RollerPlugin,
            PenPlugin,
            SpawnerPlugin,
            UiPlugin,
        ))
        .add_systems(Startup, (setup, setup_gizmo_thickness))
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        Projection::from(OrthographicProjection {
            scaling_mode: ScalingMode::AutoMin {
                min_width: 1280.0,
                min_height: 720.0,
            },
            ..OrthographicProjection::default_2d()
        }),
    ));
}

fn setup_gizmo_thickness(mut config_store: ResMut<GizmoConfigStore>) {
    let (config, _) = config_store.config_mut::<DefaultGizmoConfigGroup>();
    // Set line width in pixels. Default is usually 2.0.
    config.line.width = 5.0;
}
