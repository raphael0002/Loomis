use image::{Rgba, RgbaImage};
use sqlx::PgPool;

use super::*;
use crate::{tests::Ui, views::tests::with_owner};

fn open(ui: &mut Ui, whose: For) {
    let picture = RgbaImage::from_pixel(600, 400, Rgba([20, 120, 90, 255]));
    let opened = Opened::of(picture);
    ui.root
        .update(&mut ui.cx, |this, window, cx| {
            this.open_crop(whose, opened, window, cx);
        })
        .unwrap();
    ui.frame();
}

#[sqlx::test(migrations = "../../migrations")]
async fn my_picture_is_cut_saved_and_taken_away(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.until("the connection", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-profile");
        assert!(ui.shows("Button", "Upload picture"), "{:#?}", ui.nodes());

        open(ui, For::Me);
        assert!(ui.shows("Dialog", "Your picture"), "{:#?}", ui.nodes());
        assert!(ui.focused().starts_with("Your picture. The arrow keys"));
        ui.keys("right right plus");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Cancel");
        ui.keys("tab tab enter");
        ui.until("the picture", |ui| ui.shows("Button", "Remove picture"));
        assert!(!ui.shows("Dialog", "Your picture"));
        assert!(ui.shows("Button", "Change"));

        ui.click("remove-my-picture");
        ui.confirm();
        ui.until("the initials", |ui| ui.shows("Button", "Upload picture"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_workspace_wears_a_shape_or_a_picture(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.until("the connection", Ui::online);
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-general");
        ui.click("workspace-shape");
        assert!(ui.shows("Dialog", "Workspace shape"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Shape");
        ui.click("shape-4");
        ui.click("colour-2");
        ui.keys("ctrl-enter");
        let worn = |ui: &mut Ui| {
            let read = |this: &mut Workspace, _: &mut Window, _: &mut Context<Workspace>| {
                let model = this.engine.model();
                model
                    .workspace()
                    .map(|row| (row.look, row.picture.is_some()))
            };
            ui.root.update(&mut ui.cx, read).unwrap()
        };
        ui.until("the shape", |ui| worn(ui) == Some((Some(34), false)));
        ui.until("the dialog to go", |ui| {
            !ui.shows("Dialog", "Workspace shape")
        });

        open(ui, For::Workspace);
        ui.keys("enter");
        ui.until("the picture", |ui| worn(ui) == Some((Some(34), true)));
        ui.until("the dialog to go", |ui| {
            !ui.shows("Dialog", "Workspace picture")
        });

        open(ui, For::Workspace);
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Workspace picture"));
    })
    .await;
}
