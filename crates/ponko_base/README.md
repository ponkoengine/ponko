# ponko_base

What every part of the [Ponko](https://ponko.dev/) engine shares and nothing
else: small types that know nothing of the engine. A game doesn't depend on
this crate: `ponko` has everything in it under the paths the guide names
(`ponko::error::Error`).

It exists so that a part of the engine can be a crate of its own: it builds
in a second or two, and a crate that needs only an `Error` needs nothing more.
What goes in here depends on no other crate of the engine but `ponko_ecs`.
