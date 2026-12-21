//! artic's controls: [`Border`], [`StackPanel`], [`WrapPanel`] and the shared [`Panel`] group,
//! [`Canvas`] and its edge offsets, [`DockPanel`] and its [`Dock`] edges,
//! [`UniformGrid`], [`Grid`] and its [`RowDefinitions`] and [`ColumnDefinitions`],
//! [`UserControl`], [`TextBlock`] and the inlines inside it ([`Run`], [`Bold`], [`Italic`]), and
//! [`TextElement`], the font and brush text inherits, which [`TextFormat`] sets.

mod axis;
mod border;
mod canvas;
mod dock_panel;
mod grid;
mod inline;
mod panel;
mod stack_panel;
mod text_block;
mod text_element;
mod uniform_grid;
mod user_control;
mod wrap_panel;

pub use border::Border;
pub use canvas::Canvas;
pub use dock_panel::{Dock, DockPanel};
pub use grid::{ColumnDefinition, ColumnDefinitions, Grid, RowDefinition, RowDefinitions};
pub use inline::{Bold, Inlines, Italic, Run};
pub use panel::{Panel, PanelMethods};
pub use stack_panel::StackPanel;
pub use text_block::TextBlock;
pub use text_element::{TextElement, TextFormat, TextFormatMethods};
pub use uniform_grid::UniformGrid;
pub use user_control::UserControl;
pub use wrap_panel::WrapPanel;
