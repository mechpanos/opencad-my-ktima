//! The part of My Ktima that is not CAD and not network: what a ΚΑΕΚ looks
//! like, how the cadastre's feature service is asked for parcels, how its
//! answers are read, the little plane geometry a parcel label needs, which
//! municipality a point belongs to, and where it is on a web map.
//!
//! Nothing here opens a socket. A caller fetches the URLs this crate builds
//! and hands the response text back, which is what lets every rule below be
//! tested against saved answers.

pub mod admin;
pub mod clip;
pub mod aerial;
pub mod geom;
pub mod geotiff;
pub mod kaek;
pub mod planning;
pub mod service;
pub mod wgs84;
pub mod zones;
