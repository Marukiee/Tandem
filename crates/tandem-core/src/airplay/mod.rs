//! This device as an AirPlay speaker: an iPhone, iPad or Mac picks it in its AirPlay menu and its sound plays here.
//!
//! This is the first AirPlay, the one for sound only (RAOP): found over mDNS as `_raop._tcp`, set up over RTSP, the sound as ALAC in RTP
//! over UDP. The apps get plain samples and only have to play them. See docs/AIRPLAY.md.

pub mod alac;
pub mod dmap;
pub mod ffi;
pub mod playout;
pub mod rtp;
pub mod rsa;
pub mod rtsp;
pub mod sdp;
pub mod service;
