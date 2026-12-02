//! A kill at any step of a run that rewrites the cached answers leaves the
//! old document or the new one, never a torn file (§4.1).

use std::path::Path;

use crate::support::discovery::{self, Fakes};
use crate::support::world;
use urepo_sys::sim::{self, Faults, Kill, Outcome, World};

const CACHE: &str = "/work/.urepo/local/graph.json";
const CHANGED: &str = "packages/core: packages/proto\npackages/proto:\npackages/extra:\n";

/// The cached document, as the world holds it.
fn cache(world: &mut World) -> Option<Vec<u8>> {
    world.files().read(Path::new(CACHE)).map(<[u8]>::to_vec)
}

#[test]
fn a_kill_leaves_the_old_answers_or_the_new() {
    sim::check(|world| {
        let fakes = Fakes::new();

        let mut reference = World::new(world.seed());
        discovery::cloud(&mut reference);
        discovery::graph(&mut reference, &fakes);
        let first = reference.trace().len();
        let old = cache(&mut reference).expect("the first run writes the cache");
        world::write(&mut reference, &[("Cargo.toml", CHANGED)]);
        discovery::graph(&mut reference, &fakes);
        let second = reference.trace().len() - first;
        let new = cache(&mut reference).expect("the second run writes the cache");
        assert_ne!(old, new, "the change reaches the cache");

        discovery::cloud(world);
        discovery::graph(world, &fakes);
        world::write(world, &[("Cargo.toml", CHANGED)]);
        let step = first as u64 + world.seed() % second as u64;
        world.set_faults(Faults {
            kill: Kill::AtStep(step),
            ..Faults::NONE
        });
        let outcome = discovery::load(world, &fakes);
        assert!(
            matches!(outcome, Outcome::Killed),
            "the kill at step {step} did not happen"
        );
        let left = cache(world).expect("a kill never removes the cache");
        assert!(
            left == old || left == new,
            "a kill at step {step} tore the cache"
        );

        world.set_faults(Faults::NONE);
        discovery::graph(world, &fakes);
        assert_eq!(
            cache(world),
            Some(new),
            "the run after the kill writes the new answers"
        );
    });
}
