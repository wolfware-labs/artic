use super::Grid;
use artic_core::{RustExpr, ToRust};
use artic_layout::{GridLength, ParseGridLengthError};
use artic_macros::UiType;
use std::str::FromStr;
use std::sync::Arc;

/// Declares one track and the collection that accepts either text or staged tracks.
macro_rules! definitions {
    ($track:ident, $list:ident, $size:ident, $axis:literal) => {
        #[doc = concat!("One grid ", $axis, ". Its default length is one star.")]
        #[derive(Debug, Clone, Copy, Default, PartialEq, UiType)]
        #[ui(value)]
        pub struct $track {
            #[doc = concat!("The ", $axis, "'s ", stringify!($size), ".")]
            #[ui]
            pub $size: GridLength,
        }

        impl ToRust for $track {
            fn to_rust(&self, out: &mut RustExpr) {
                out.struct_literal(
                    env!("CARGO_CRATE_NAME"),
                    stringify!($track),
                    &[(stringify!($size), &self.$size)],
                );
            }
        }

        #[doc = concat!("The grid's ", $axis, "s in order. An empty list means one star track.")]
        #[derive(Debug, Clone, Default, PartialEq, UiType)]
        #[ui(value, text)]
        pub struct $list {
            /// One definition per track.
            #[ui(content(max = Grid::MAX_TRACKS))]
            pub items: Arc<[$track]>,
        }

        impl FromStr for $list {
            type Err = ParseGridLengthError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let lengths = GridLength::parse_list(text, Grid::MAX_TRACKS).map_err(|error| {
                    ParseGridLengthError {
                        type_name: stringify!($list),
                        ..error
                    }
                })?;
                let items = lengths.into_iter().map(|$size| $track { $size }).collect();
                Ok(Self { items })
            }
        }

        impl ToRust for $list {
            fn to_rust(&self, out: &mut RustExpr) {
                out.struct_literal(
                    env!("CARGO_CRATE_NAME"),
                    stringify!($list),
                    &[("items", &self.items)],
                );
            }
        }
    };
}

definitions!(RowDefinition, RowDefinitions, height, "row");
definitions!(ColumnDefinition, ColumnDefinitions, width, "column");
