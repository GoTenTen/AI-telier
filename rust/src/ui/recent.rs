//! The foot of the side bar's list: the last projects and the last discussions,
//! a few of each, to go back to in one click. The discussions are those of the
//! project named at the top of the bar.

use std::cmp::Reverse;

use super::pages::{badge, day_of};
use super::sign::Sign;
use super::*;

/// How many of each are listed.
const SHOWN: usize = 4;
const ROW: f32 = 28.0;

/// The projects, the last worked on first, each with when that was: now for one
/// with a session open, never (0) for one without a discussion.
fn last_projects(projects: &[Value], tasks: &[Value]) -> Vec<(String, f64)> {
    let mut found: Vec<(String, f64)> = projects.iter().filter_map(|project| {
        let name = project["name"].as_str()?;
        let used = tasks.iter().filter(|t| t["project"] == name)
            .map(|t| if t["running"] == true { f64::INFINITY } else { t["used"].as_f64().unwrap_or(0.0) }).fold(0.0, f64::max);
        Some((name.to_owned(), used))
    }).collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found
}

/// A project's paused discussions, the last used first; those open are listed above them.
fn last_discussions(tasks: &[Value], project: &str) -> Vec<Value> {
    let mut found: Vec<Value> = tasks.iter().filter(|t| t["project"] == project && t["running"] != true && !put_away(t)).cloned().collect();
    found.sort_by_key(|t| Reverse(t["used"].as_f64().unwrap_or(0.0) as i64));
    found
}

/// A group's name, as « En cours » has it.
fn heading(ui: &mut egui::Ui, name: &str) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    ui.painter().text(egui::pos2(rect.left() + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, name, theme::bold(12.5), theme::WEAK());
    rect
}

/// One line: a picture drawn at its start, a name cut to its room, and when.
fn line(ui: &mut egui::Ui, which: &str, said: String, name: &str, role: Mark, when: &str, picture: impl FnOnce(&egui::Painter, egui::Pos2)) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    // Named after what it leads to: the list can change while its menu is open.
    let response = ui.interact(rect, egui::Id::new(("recent", which)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &said));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, theme::round(7.0), theme::IDLE());
    }
    picture(painter, egui::pos2(rect.left() + 13.0, rect.center().y));
    let when = painter.layout_no_wrap(when.to_owned(), egui::FontId::proportional(11.0), theme::WEAK());
    let from = rect.left() + 30.0;
    let until = rect.right() - 8.0 - when.size().x;
    let font = egui::FontId::proportional(13.0);
    let (shown, cut) = elide(ui, name, &font, (until - 8.0 - from - role.room()).max(20.0));
    let ink = if response.hovered() { theme::TEXT() } else { theme::TEXT().gamma_multiply(0.85) };
    let named = painter.text(egui::pos2(from, rect.center().y), egui::Align2::LEFT_CENTER, shown, font, ink);
    role.after(painter, egui::pos2(named.right(), rect.center().y));
    painter.galley(egui::pos2(until, rect.center().y - when.size().y / 2.0), when, theme::WEAK());
    if cut {
        whole_on_rest(&response, name);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl App {
    /// The last projects, then the last discussions of the one at the top of the bar.
    pub(super) fn recent(&mut self, ui: &mut egui::Ui) {
        let list = |key: &str| self.state[key].as_array().cloned().unwrap_or_default();
        let tasks = list("tasks");
        let projects = last_projects(&list("project_list"), &tasks);
        if !projects.is_empty() {
            block(ui, |ui| self.recent_projects(ui, &projects));
        }
        let discussions = last_discussions(&tasks, &self.current_project());
        if !discussions.is_empty() {
            block(ui, |ui| {
                heading(ui, "Discussions récentes");
                for task in discussions.iter().take(SHOWN) {
                    let name = task["title"].as_str().unwrap_or("");
                    let when = task["used"].as_f64().map(day_of).unwrap_or_default();
                    // By its id: two can have the same title.
                    let row = line(ui, task["id"].as_str().unwrap_or(""), format!("Discussion récente : {name}"), name, Mark::of(task), &when, |painter, at| {
                        self.sign(painter, egui::Id::new(("recent sign", task["id"].as_str().unwrap_or(""))), at, 16.0, Sign::Paused);
                    });
                    if row.clicked() {
                        self.open_task(task);
                    }
                    self.task_menu(&row, task);
                }
            });
        }
    }

    fn recent_projects(&mut self, ui: &mut egui::Ui, projects: &[(String, f64)]) {
        let rect = heading(ui, "Projets récents");
        if projects.len() > SHOWN {
            let place = egui::Rect::from_min_max(egui::pos2(rect.right() - 64.0, rect.top()), rect.max);
            let all = ui.interact(place, egui::Id::new("recent projects, all"), Sense::click());
            all.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Voir tous les projets"));
            let ink = if all.hovered() { theme::TEXT() } else { theme::WEAK() };
            ui.painter().text(egui::pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, "Tout voir ›", egui::FontId::proportional(11.0), ink);
            if all.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.go(Tab::Projects, None);
            }
        }
        for (name, used) in projects.iter().take(SHOWN) {
            let when = if used.is_infinite() { "ouvert".to_owned() } else if *used > 0.0 { day_of(*used) } else { String::new() };
            let row = line(ui, name, format!("Projet récent : {name}"), name, Mark::Dot, &when, |painter, at| {
                badge(painter, egui::Rect::from_center_size(at, vec2(18.0, 18.0)), name);
            });
            if row.clicked() {
                // It becomes the one at the top of the bar: the bar lists its discussions.
                if *name != self.current_project() {
                    self.setting("project", name);
                    self.project_read = Instant::now() - std::time::Duration::from_secs(60);
                }
                self.go(Tab::Projects, Some(name.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_last_worked_on_comes_first() {
        let projects = [json!({"name": "Never"}), json!({"name": "Old"}), json!({"name": "New"}), json!({"name": "Open"})];
        let tasks = [json!({"project": "Old", "used": 10.0}), json!({"project": "New", "used": 5.0}), json!({"project": "New", "used": 20.0}),
                     json!({"project": "Open", "used": 1.0, "running": true})];
        let names: Vec<String> = last_projects(&projects, &tasks).into_iter().map(|p| p.0).collect();
        assert_eq!(names, ["Open", "New", "Old", "Never"]);
    }

    #[test]
    fn only_the_projects_paused_discussions_are_recent() {
        let tasks = [json!({"project": "Demo", "title": "old", "used": 1.0}), json!({"project": "Demo", "title": "open", "used": 9.0, "running": true}),
                     json!({"project": "Demo", "title": "filed", "used": 8.0, "finished": 8.0}), json!({"project": "Demo", "title": "new", "used": 5.0}),
                     json!({"project": "Other", "title": "elsewhere", "used": 7.0})];
        let titles: Vec<Value> = last_discussions(&tasks, "Demo").iter().map(|t| t["title"].clone()).collect();
        assert_eq!(titles, ["new", "old"]);
    }
}
