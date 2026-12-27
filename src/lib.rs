// Numeric image code: index loops over several arrays, long stage signatures, and comparisons
// written as `!(x > 0.0)` on purpose so that NaN is rejected.
#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::nonminimal_bool,
    clippy::comparison_chain
)]

pub mod analysis;
mod detail;
mod tone;
pub mod selective;
pub mod sky;
pub mod experiment;
pub mod editor;
mod agent;
pub mod archive;
pub mod calib;
pub mod cli;
pub mod color;
pub mod config;
mod coverage;
mod residual;
pub mod darks;
#[cfg(any(all(target_os = "macos", not(feature = "cuda")), test))]
mod deconv_model;
pub mod doctor;
pub mod error;
pub mod framestore;
pub mod finals;
pub mod finish;
pub mod fits;
pub mod gaia_xp;
pub mod get_starnet;
pub mod gpu;
pub mod image_io;
pub mod import;
pub mod inspect;
mod inspection;
pub mod models;
pub mod mosaic;
pub mod onnx;
pub mod paths;
pub mod pipeline;
pub mod plan;
pub mod profile;
pub mod register;
pub mod stack;
mod stack_guard;
mod stack_sources;
mod stack_maps;
mod stack_report;
pub mod star_reduce;
pub mod starnet;
pub mod stars;
pub mod stretch;

#[cfg(test)]
mod tests;
