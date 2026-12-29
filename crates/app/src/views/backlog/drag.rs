//! A task dragged near the top or bottom of the Backlog page moves the page on, so that it can
//! reach a group out of view.
use std::time::Duration;

use gpui_kit::{Div, DragMoveEvent, Stateful, point, prelude::*};

use crate::{
    scale::px,
    views::{Workspace, board::DraggedCard},
};

/// How near the edge it starts, and how far each step goes.
const EDGE: f32 = 56.;
const STEP: f32 = 10.;

pub(super) fn follow(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_drag_move::<DraggedCard>(cx.listener(|this, event, _, cx| near_edge(this, event, cx)))
}

fn near_edge(
    this: &mut Workspace,
    event: &DragMoveEvent<DraggedCard>,
    cx: &mut Context<Workspace>,
) {
    let Some(screen) = &mut this.backlog else {
        return;
    };
    let (at, view) = (event.event.position, event.bounds);
    screen.edge = match at.y {
        _ if !view.contains(&at) => 0.,
        y if y < view.top() + px(EDGE) => STEP,
        y if y > view.bottom() - px(EDGE) => -STEP,
        _ => 0.,
    };
    if screen.edge == 0. {
        screen.moving = None;
    } else if screen.moving.is_none() {
        screen.moving = Some(cx.spawn(async move |this, cx| {
            loop {
                let step = Duration::from_millis(16);
                cx.background_executor().timer(step).await;
                if !matches!(this.update(cx, move_on), Ok(true)) {
                    break;
                }
            }
        }));
    }
}

/// One step; false once the task was dropped.
fn move_on(this: &mut Workspace, cx: &mut Context<Workspace>) -> bool {
    let Some(screen) = &mut this.backlog else {
        return false;
    };
    if !cx.has_active_drag() {
        screen.moving = None;
        return false;
    }
    let scroll = &screen.walk.scroll;
    let (now, most) = (scroll.offset(), scroll.max_offset());
    let y = (now.y + px(screen.edge)).clamp(-most.y, px(0.));
    scroll.set_offset(point(now.x, y));
    cx.notify();
    true
}
