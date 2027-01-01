//! Solid JAK CAM core.
//!
//! The "Fertigen" (manufacture) workspace of Solid JAK, without UI: a tool library, a machine
//! library, setups with stock and work offset, operations that produce toolpaths, a Mach4 post
//! processor with tool changes and a setup sheet. User-facing text is German.
//!
//! Units: millimetres, mm/min, rpm. Coordinates are in the work coordinate system (G54…).
//!
//! Operations: facing (`Planen`), drilling (`Bohren`), 2D contour (`2D-Kontur`), 2D pocket
//! (`2D-Tasche`), slot (`Nut`), bore milling (`Bohrfräsen`) and 2D chamfer (`2D-Fase`).
//! Everything is plain data (serde), so libraries and programs are stored as JSON.
//!
//! [`kinematics`] moves JAK's drawn mill (`fraesmaschine_v22.step`) for "Mit Maschine
//! simulieren".

pub mod checklist;
pub mod fixture;
pub mod fmt;
pub mod fusion_import;
pub mod geom2d;
pub mod heights;
pub mod holder;
pub mod hint;
pub mod json;
pub mod kinematics;
pub mod limits;
pub mod edit;
pub mod linking;
pub mod feeds;
pub mod load;
pub mod machine;
pub mod material;
mod memo;
pub mod multi;
pub mod ncread;
pub mod pick;
pub mod ops;
pub mod open_sides;
pub mod own_values;
pub mod pattern;
pub mod picture;
pub mod post;
pub mod probe;
pub mod preflight;
pub mod program;
pub mod rest_only;
pub mod resume;
pub mod setup_sheet;
pub mod sheet_drawing;
pub mod stock;
pub mod stocksim;
pub mod surface;
pub mod time;
pub mod tool;
pub mod toolpath;
pub mod vise_setup;

pub use mitcad_adaptive::stop;
pub use geom2d::Shape;
pub use heights::{HeightFrom, HeightSpec, Heights};
pub use holder::{Holder, HolderSegment};
pub use machine::{Machine, ToolChangeMode};
pub use material::Material;
pub use multi::{PartOrder, Parts};
pub use program::{ManualKind, ManualNcParams, NcProgram, Operation, OperationKind, Section, Setup, Side, Stock};
pub use stock::{ModelExtent, OffsetMode, Orientation, OriginMode, OriginSpec, PartSide, StockMode, StockShape, StockSpec};
pub use tool::{Coolant, CuttingData, Preset, Tool, ToolKind, ToolLibrary, ToolMaterial};
pub use toolpath::{Move, Toolpath};
