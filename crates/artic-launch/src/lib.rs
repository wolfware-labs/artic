//! Start an artic app on the desktop with [`run`] or [`macro@main`].

mod desktop;

pub use artic_macros::main;
pub use desktop::run;

/// Entry points for the generated main function.
#[doc(hidden)]
pub mod __private {
    use artic::App;
    pub use artic::Report;

    /// The two return shapes accepted by the launcher.
    #[diagnostic::on_unimplemented(
        message = "`#[artic_launch::main]`'s function returns `{Self}`, \
                   expected `artic::App` or `Result<artic::App, E>`",
        note = "`E` must be an error type (`std::error::Error + 'static`) or `artic::Report`"
    )]
    pub trait IntoApp {
        fn into_app(self) -> Result<App, Report>;
    }

    impl IntoApp for App {
        fn into_app(self) -> Result<App, Report> {
            Ok(self)
        }
    }

    #[diagnostic::do_not_recommend]
    impl<E: Into<Report>> IntoApp for Result<App, E> {
        fn into_app(self) -> Result<App, Report> {
            self.map_err(Into::into)
        }
    }

    pub fn launch(app: impl IntoApp) -> Result<(), Report> {
        launch_with(app, super::run)
    }

    pub(crate) fn launch_with(
        app: impl IntoApp,
        run: impl FnOnce(App) -> Result<(), Report>,
    ) -> Result<(), Report> {
        run(app.into_app()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic::element::Application;
    use artic::{App, Report, UiTree};
    use std::io;
    use std::rc::Rc;

    // A hand-written main needs only the facade's app and report.
    #[test]
    fn run_takes_an_app() {
        let _: fn(App) -> Result<(), Report> = run;
    }

    // Each return shape hands the original app to the runner exactly once.
    #[test]
    fn both_shapes_reach_the_runner() {
        let token = Rc::new(());
        let builder = || {
            let held = Rc::clone(&token);
            move |tree: &mut UiTree| {
                drop(held);
                Application::new().build(tree)
            }
        };
        let build = builder();
        assert_eq!(Rc::strong_count(&token), 2);
        build(&mut UiTree::new());
        assert_eq!(Rc::strong_count(&token), 1);

        let app = || App::new(builder());
        let mut calls = 0;
        let mut record = |received: App| {
            assert_eq!(Rc::strong_count(&token), 2);
            drop(received);
            assert_eq!(Rc::strong_count(&token), 1);
            calls += 1;
            Ok(())
        };

        __private::launch_with(app(), &mut record).unwrap();
        __private::launch_with(Ok::<_, io::Error>(app()), record).unwrap();
        assert_eq!(calls, 2);
    }

    #[derive(Debug, thiserror::Error)]
    #[error("outer")]
    struct Failure(#[source] io::Error);

    // Construction failures keep their causes and never reach the runner.
    #[test]
    fn an_error_skips_the_runner() {
        let failed = || Err::<App, _>(Failure(io::Error::other("inner")));
        let report =
            __private::launch_with(failed(), |_| panic!("the runner must stay idle")).unwrap_err();
        assert_eq!(format!("{report:?}"), "outer: inner");
        assert_eq!(
            format!("{:?}", __private::launch(failed()).unwrap_err()),
            "outer: inner"
        );
    }

    // A failure returned by the runner reaches main unchanged.
    #[test]
    fn a_runner_error_reaches_main() {
        let app = App::new(|tree| Application::new().build(tree));
        let report =
            __private::launch_with(app, |_| Err(io::Error::other("runner").into())).unwrap_err();
        assert_eq!(format!("{report:?}"), "runner");
    }
}
