//! The service against a printer made of software, over real connections on this computer.
//!
//! The tests with a picture need `go2rtc` and `ffmpeg`: from the variables `GO2RTC` and `FFMPEG`, or from the
//! `PATH`.

mod house;
mod messages;
mod phone;

mod access;
mod alerts;
mod camera;
mod connect;
mod evening;
mod presses;
mod restarts;
mod transfers;
