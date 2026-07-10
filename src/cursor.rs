use bevy::prelude::*;

use crate::AppSet;

pub struct CursorPlugin;

#[derive(Resource)]
pub struct CursorWorld {
    pub cursor_pos: Option<Vec2>,
}

impl Plugin for CursorPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(CursorWorld { cursor_pos: None });
        app.add_systems(Update, update_cursor_pos.in_set(AppSet::Input));
    }
}

fn update_cursor_pos(
    window: Single<&Window>,
    mut cursor_world: ResMut<CursorWorld>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
) {
    let Some(cursor_position) = window.cursor_position() else {
        cursor_world.cursor_pos = None;
        return;
    };

    let (camera, camera_transform) = camera.into_inner();

    let Ok(world_pos) = camera.viewport_to_world_2d(camera_transform, cursor_position) else {
        cursor_world.cursor_pos = None;
        return;
    };

    cursor_world.cursor_pos = Some(world_pos);
}
