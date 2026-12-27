//! What the Themes section of the settings does.

use crate::platform::files::FileRequest;
use crate::theme::{Theme, ThemeError};
use crate::ui::app::App;
use crate::ui::dialogs::{Input, Message};
use crate::ui::pages::settings::themes::Themes;

const FILES: (&str, &[&str]) = ("RAM themes", &["ramtheme"]);

impl App {
    fn themes(&mut self) -> &mut Themes {
        &mut self.pages.settings.themes
    }

    fn theme_error(&mut self, error: ThemeError) {
        self.core
            .open(Message::warning("Theme could not be updated", error.0));
    }

    pub fn edit_theme(&mut self, change: impl FnOnce(&mut Theme)) {
        self.pages.settings.themes.edit(&mut self.core, change);
    }

    /// Activates a saved theme and edits it from now on.
    fn use_theme(&mut self, theme: &Theme) -> Result<(), ThemeError> {
        self.core.appearance.activate(theme)?;
        self.themes().adopt(theme);
        Ok(())
    }

    fn reload_themes(&mut self) {
        self.pages.settings.themes.reload(&self.core);
    }

    /// Runs `work` on another thread while the editor waits. `done` gets the result.
    fn run_theme_work<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> Result<T, ThemeError> + Send + 'static,
        done: impl FnOnce(&mut Self, T) -> Result<(), ThemeError> + Send + 'static,
    ) {
        self.themes().busy = true;
        self.core.tasks.run("theme", work, move |app, result| {
            app.themes().busy = false;
            if let Err(error) = result.and_then(|result| done(app, result)) {
                app.theme_error(error);
            }
        });
    }

    fn discard_theme_import(&mut self) -> Result<(), ThemeError> {
        if let Some(import) = &self.pages.settings.themes.import {
            self.core.appearance.library.discard_import(import)?;
            self.themes().import = None;
        }
        Ok(())
    }

    /// Goes back to the saved theme. Returns whether that worked.
    pub fn revert_theme(&mut self) -> bool {
        if self.themes().busy {
            return false;
        }
        let baseline = self.themes().baseline.clone();
        let reverted = self
            .core
            .appearance
            .apply(&baseline)
            .and_then(|()| self.discard_theme_import());
        if let Err(error) = reverted {
            let draft = self.themes().draft.clone();
            let _ = self.core.appearance.apply(&draft);
            self.theme_error(error);
            return false;
        }
        self.themes().adopt(&baseline);
        true
    }

    /// Runs `then` once there are no unsaved changes. The user can also stay here.
    pub fn leave_theme(&mut self, then: impl FnOnce(&mut Self) + 'static) {
        if self.themes().busy {
            return;
        }
        if !self.themes().is_changed() {
            return match self.discard_theme_import() {
                Ok(()) => then(self),
                Err(error) => self.theme_error(error),
            };
        }
        // Only one of the two answers runs.
        let then = std::rc::Rc::new(std::cell::Cell::new(Some(then)));
        let other = then.clone();
        self.core.open(Message::unsaved(
            "Unsaved theme changes",
            "Save your theme changes before continuing?",
            move |app| {
                app.save_theme(None, move |app| {
                    if let Some(then) = then.take() {
                        then(app);
                    }
                });
            },
            move |app| {
                if app.revert_theme()
                    && let Some(then) = other.take()
                {
                    then(app);
                }
            },
        ));
    }

    /// Saves the changes, asks for a name first when the theme is new. `then` runs when it worked.
    pub fn save_theme(&mut self, name: Option<String>, then: impl FnOnce(&mut Self) + 'static) {
        if self.themes().busy {
            return;
        }
        if !self.themes().is_changed() {
            return then(self);
        }
        let draft = self.themes().draft.clone();
        if draft.id.is_empty() {
            let Some(name) = &name else {
                let question =
                    Input::new("Save theme", "Theme name", &draft.name, move |app, name| {
                        app.save_theme(Some(name), then);
                    });
                return self.core.open(question);
            };
            if !(1..=80).contains(&name.trim().chars().count()) {
                return self.theme_error(ThemeError::new(
                    "Enter a theme name between 1 and 80 characters.",
                ));
            }
        }
        // The continuation stays on this thread.
        self.after_theme_save = Some(Box::new(then));
        let library = self.core.appearance.library.clone();
        self.run_theme_work(
            move || library.save(&draft, name.as_deref()),
            |app, theme| {
                app.use_theme(&theme)?;
                app.reload_themes();
                app.discard_theme_import()?;
                if let Some(then) = app.after_theme_save.take() {
                    then(app);
                }
                Ok(())
            },
        );
    }

    pub fn select_theme(&mut self, id: String) {
        let page = self.themes();
        if page.busy || (id == page.baseline.id && !page.is_changed()) {
            return;
        }
        // A built-in theme keeps the background, so nothing is lost when only that changed.
        let is_builtin = id.starts_with("builtin:");
        let same = Theme {
            id: page.baseline.id.clone(),
            background: page.baseline.background.clone(),
            ..page.draft.clone()
        };
        if is_builtin && !page.is_new && same == page.baseline {
            self.switch_theme(&id);
        } else {
            self.leave_theme(move |app| app.switch_theme(&id));
        }
    }

    fn switch_theme(&mut self, id: &str) {
        let background = self.themes().draft.background.clone();
        let result = self.core.appearance.library.load(id).and_then(|theme| {
            let mut combined = theme.clone();
            if theme.is_builtin() && background.enabled && !background.path.is_empty() {
                combined.background = background;
            }
            if combined == theme {
                return self.use_theme(&theme);
            }
            combined.id.clear();
            self.core.appearance.library.activate(&theme.id)?;
            self.core.appearance.apply(&combined)?;
            self.themes().adopt(&theme);
            self.themes().draft = combined;
            Ok(())
        });
        if let Err(error) = result {
            self.theme_error(error);
        }
    }

    /// Starts a new theme that looks like the one shown now.
    pub fn new_theme(&mut self) {
        let mut draft = self.themes().draft.clone();
        draft.id.clear();
        draft.starting_colors = draft.colors;
        draft.starting_customized = draft.customized.clone();
        match self.core.appearance.apply(&draft) {
            Ok(()) => {
                self.themes().draft = draft;
                self.themes().is_new = true;
            }
            Err(error) => self.theme_error(error),
        }
    }

    pub fn rename_theme(&mut self) {
        self.leave_theme(|app| {
            let theme = app.themes().baseline.clone();
            app.core.open(Input::new(
                "Rename theme",
                "Theme name",
                &theme.name,
                move |app, name| {
                    let library = app.core.appearance.library.clone();
                    app.run_theme_work(
                        move || library.rename(&theme.id, &name),
                        |app, theme| {
                            app.use_theme(&theme)?;
                            app.reload_themes();
                            Ok(())
                        },
                    );
                },
            ));
        });
    }

    pub fn delete_theme(&mut self) {
        self.leave_theme(|app| {
            let theme = app.themes().baseline.clone();
            let text = format!("Delete \"{}\"?", theme.name);
            app.core.ask("Delete theme", text, false, move |app| {
                app.delete_theme_now(theme)
            });
        });
    }

    fn delete_theme_now(&mut self, theme: Theme) {
        // The background file has to be closed before it can be deleted.
        let playing = self.core.appearance.background.stop();
        if let Err(error) = self.core.appearance.apply(&Theme::default()) {
            return self.theme_error(error);
        }
        let library = self.core.appearance.library.clone();
        let work = move || {
            if let Some(thread) = playing {
                let _ = thread.join();
            }
            Ok((library.delete(&theme.id), library.load(&theme.id)))
        };
        self.run_theme_work(work, |app, (deleted, rest)| {
            let theme = if deleted.is_ok() {
                Theme::default()
            } else {
                rest.clone().unwrap_or_default()
            };
            app.use_theme(&theme)?;
            app.reload_themes();
            deleted.map_err(|error| {
                ThemeError(if rest.is_ok() {
                    format!(
                        "{error}\nThe previous saved theme is still active. \
                         Close programs using its files and try again."
                    )
                } else {
                    format!(
                        "{error}\nThe previous theme is no longer available. \
                         Default is active; keep any remaining theme files for recovery."
                    )
                })
            })
        });
    }

    pub fn choose_theme_to_import(&mut self) {
        self.core.choose_file(
            FileRequest::open("Import theme").filter(FILES.0, FILES.1),
            |app, path| {
                app.import_theme(path);
            },
        );
    }

    pub fn import_theme(&mut self, path: std::path::PathBuf) {
        self.leave_theme(move |app| {
            let library = app.core.appearance.library.clone();
            app.run_theme_work(
                move || library.import(&path),
                |app, import| {
                    app.core.appearance.apply(&import.theme)?;
                    let page = app.themes();
                    page.draft = import.theme.clone();
                    page.import = Some(import);
                    page.is_new = true;
                    Ok(())
                },
            );
        });
    }

    pub fn export_theme(&mut self) {
        let request = FileRequest::save("Export theme", "theme.ramtheme").filter(FILES.0, FILES.1);
        self.core.choose_file(request, |app, mut path| {
            if !path
                .extension()
                .is_some_and(|ending| ending.eq_ignore_ascii_case("ramtheme"))
            {
                path.as_mut_os_string().push(".ramtheme");
            }
            let theme = app.themes().draft.clone();
            let library = app.core.appearance.library.clone();
            app.run_theme_work(move || library.export(&theme, &path), |_, ()| Ok(()));
        });
    }
}
