pub mod archive;
pub mod calib;
pub mod cli;
pub mod color;
pub mod config;
pub mod darks;
pub mod doctor;
pub mod error;
pub mod finish;
pub mod fits;
pub mod gaia_xp;
pub mod get_starnet;
pub mod gpu;
pub mod image_io;
pub mod models;
pub mod mosaic;
pub mod onnx;
pub mod paths;
pub mod pipeline;
pub mod plan;
pub mod register;
pub mod stack;
pub mod star_reduce;
pub mod starnet;
pub mod stars;
pub mod stretch;

#[cfg(test)]
mod tests;
