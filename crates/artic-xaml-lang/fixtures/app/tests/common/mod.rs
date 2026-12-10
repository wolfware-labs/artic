// The login view's compiled status line and how to read it, shared by the hot reload tests and
// bench.

use artic::core::tree::{Handle, UiTree};
use artic_xaml_compiler_fixture_app::views::login::LoginView;

/// The login view as the app compiled it: what its status line says without a file.
pub const COMPILED: &str = "Signed out";

/// What a login view built in `tree` says in its status line.
pub fn status(tree: &UiTree, login: Handle<LoginView>) -> String {
    login.get(tree).status().get(tree).text.get()
}

/// What the status line of a login view built on the current thread says.
pub fn login_status() -> String {
    let mut tree = UiTree::new();
    let login = LoginView::create(&mut tree);
    status(&tree, login)
}
