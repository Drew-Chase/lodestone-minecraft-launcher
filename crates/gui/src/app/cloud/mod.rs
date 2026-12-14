//! Cloud sync: the instance's versions on the Lodestone website. The push engine sends an owner's instance as a new
//! version; the link between an instance and its cloud copy, and the controls, come with it (roadmap 3.6).

// Nothing calls the push yet: roadmap 3.6 adds the cloud link and the instance page's controls that start it.
#[allow(dead_code, reason = "the push engine is wired to the instance page by roadmap 3.6")]
pub mod push;
