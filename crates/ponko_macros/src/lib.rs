//! Derive macros for Ponko. Use them through `ponko` or `ponko_ecs`, which
//! re-export them next to the traits they implement:
//!
//! ```
//! # use ecs as ponko_ecs; // the dev-dependency's name here
//! use ponko_ecs::{Component, World};
//!
//! #[derive(Component)]
//! struct Health(f32);
//!
//! let mut world = World::new();
//! let e = world.spawn((Health(10.0),));
//! assert_eq!(world.get::<Health>(e).map(|h| h.0), Some(10.0));
//! ```
//!
//! With `ponko`, the derive comes in through `use ponko::prelude::*;`. The
//! guide's [ECS chapter](https://ponko.dev/guide/ecs.html) explains
//! components.

#![deny(missing_docs)]

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::{DeriveInput, Ident, parse_macro_input, parse_quote};

use manifest::{Found, crate_name};

mod manifest;
mod notes;
mod replicate;
mod resource;

/// Makes a type a component: `#[derive(Component)]` writes
/// `impl Component for Type {}`.
///
/// The type must be `Send + Sync + 'static`. A generic type is a component
/// for the arguments that make it one.
///
/// In a crate that depends on `ponko`, a type without generics that also
/// derives serde's `Serialize` and `Deserialize` is reflected by itself: it
/// is in saves, prefabs, the inspector and the agent tools, with no call in
/// setup. Two options change that:
///
/// - `#[component(name = "Door")]`: its name there, instead of the type's.
///   Two types with the same name need it;
/// - `#[component(no_reflect)]`: kept out.
///
/// `#[component(requires(..))]` names the components an
/// entity with this one needs (see `Component::requires`): a type alone
/// starts at its `Default`, `Type = expression` at that value.
///
/// ```
/// # use ecs as ponko_ecs; // the dev-dependency's name here
/// use ponko_ecs::{Component, World};
///
/// #[derive(Component, Default)]
/// struct Position(f32, f32);
/// #[derive(Component)]
/// struct Health(u32);
///
/// #[derive(Component)]
/// #[component(requires(Position, Health = Health(100)))]
/// struct Enemy;
///
/// let mut world = World::new();
/// let e = world.spawn((Enemy,));
/// assert_eq!(world.get::<Health>(e).map(|h| h.0), Some(100));
/// ```
///
/// An expression runs once per entity that needs the value, as the body
/// of a closure without captures (`|| expression`). A comma in it that
/// isn't inside brackets ends it: wrap such an expression in parentheses.
///
/// `#[field(..)]` on a field tells the editor and agents what its type
/// can't: `range = 0.0..=10.0` for a slider, `limit = 0.0..=1.0` for one
/// that nobody leaves, `unit = "m/s"`, `angle` (radians, shown in degrees),
/// `asset = "image"`, `handle = "radius"`, `read_only`. The doc comments are
/// their help. Code can still write any value. See the guide's
/// [What tools know of a field](https://ponko.dev/guide/reflection.html#what-tools-know-of-a-field).
#[proc_macro_derive(Component, attributes(component, field))]
pub fn derive_component(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match component(input) {
        Ok(tokens) => tokens.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// Makes a resource part of the game's state: `#[derive(Resource)]` puts it
/// where a game's own components are by themselves, with no call in setup.
/// Use it through `ponko::prelude::*`.
///
/// - With serde's `Serialize` and `Deserialize` too, it is in saves, the
///   inspector and the agent tools.
/// - With `Clone`, it goes back when the game does: in a rewind, a rollback
///   and every other snapshot of the world.
///
/// `World::insert_resource` takes any type, with this derive or without.
/// Options change what it does:
///
/// - `#[resource(name = "Purse")]`: its name in saves and tools, instead of
///   the type's. Two types with the same name need it;
/// - `#[resource(no_save)]`: tools see it, but saves don't have it: numbers
///   to tune, which come from a file;
/// - `#[resource(no_reflect)]`: neither tools nor saves have it: what the
///   game makes again, or what only the picture needs;
/// - `#[resource(no_snapshot)]`: it stays as it is when the game goes back.
///
/// The doc comments and the `#[field(..)]` options of the fields are for
/// tools, as with `#[derive(Component)]`. A generic type is a resource of its
/// own for each argument, which a derive can't list: call
/// `ctx.world.reflect_resource::<Type<Argument>>()` and
/// `ctx.world.snapshot_resource::<Type<Argument>>()` in setup for those.
#[proc_macro_derive(Resource, attributes(resource, field))]
pub fn derive_resource(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match resource::resource(&input) {
        Ok(tokens) => tokens.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// Tells the editor and agents about a type that is neither a component nor a
/// resource: an event, or a type inside a component. `#[derive(Describe)]`
/// writes down its doc comments and the `#[field(..)]` options of its fields,
/// as `#[derive(Component)]` does. Without it they know its shape alone. Use
/// it through `ponko::prelude::*`.
#[proc_macro_derive(Describe, attributes(field))]
pub fn derive_describe(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let Some(reflect) = paths().notes else {
        let error = "`Describe` is for tools of the engine: this crate needs `ponko`, not `ponko_ecs` alone";
        return syn::Error::new_spanned(&input.ident, error).to_compile_error().into();
    };
    match notes::notes(&input, &reflect) {
        Ok(tokens) => tokens.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// Makes a struct, or an enum without data, replicated over the network:
/// `#[derive(Replicate)]` writes `ponko::net::Replicate`, visiting every
/// field in order. Use it through `ponko::net::Replicate`.
///
/// Each field's type implements `ponko::net::ReplicateField` (numbers,
/// `bool`, `Vec2`, `Vec3`, `Quat`, `NetId`, what derives `Replicate` too,
/// and arrays of these), and
/// `#[replicate(..)]` says how it travels:
///
/// - nothing: exact (32 bits for a float);
/// - `min = .., max = .., step = ..`: a float (or each part of a vector)
///   rounded to `step` within the range;
/// - `angle` (with `bits = n`, 12 by default): an angle in radians,
///   wrapping;
/// - `bits = n`: an integer in `n` bits, or a rotation in `2 + 3n` bits;
/// - `skip`: not sent.
#[proc_macro_derive(Replicate, attributes(replicate))]
pub fn derive_replicate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match replicate::replicate(input) {
        Ok(tokens) => tokens.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn component(mut input: DeriveInput) -> syn::Result<TokenStream2> {
    let Options {
        required,
        name: reflected_name,
        no_reflect,
        disables,
    } = options(&input)?;
    let Paths {
        component: trait_path,
        requires: requires_path,
        ecs: ecs_root,
        reflect,
        notes,
    } = paths();
    // Checked in any case, so that a typo is found with `ponko_ecs` alone too.
    let checked = notes::notes(&input, notes.as_ref().unwrap_or(&TokenStream2::new()))?;
    let notes = notes.filter(|_| !no_reflect).map(|_| checked);
    let concrete = input.generics.params.is_empty();
    let name = &input.ident;
    // A generic type is a component where its arguments make it one, without
    // asking for bounds on each parameter.
    if !input.generics.params.is_empty() {
        input
            .generics
            .make_where_clause()
            .predicates
            .push(parse_quote!(Self: ::core::marker::Send + ::core::marker::Sync + 'static));
    }
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    // A `Clone` type tells snapshots how to copy it. Only for a concrete
    // type: the probe decides where it is written, and a generic one's
    // arguments aren't known there (`World::register_clone` covers those).
    let snapshot = if concrete {
        quote! {
            fn __snapshot_clone() -> ::core::option::Option<#ecs_root::__snapshot::CloneFn> {
                #[allow(unused_imports)]
                use #ecs_root::__snapshot::{NotClone as _, ViaClone as _};
                (&&#ecs_root::__snapshot::Probe::<Self>::NEW).clone_fn()
            }
        }
    } else {
        quote!()
    };
    let body = if required.is_empty() {
        quote!()
    } else {
        let adds = required.iter().map(|Required { ty, value }| match value {
            Some(value) => quote!(required.add::<#ty>(|| #value);),
            None => quote!(required.add::<#ty>(<#ty as ::core::default::Default>::default);),
        });
        quote! {
            fn requires(required: &mut #requires_path<'_>) {
                #(#adds)*
            }
        }
    };
    // Serde's traits are noticed like `Clone` above, so only for a concrete
    // type too. The entry in the engine's list is made at link time.
    let listed = reflect.filter(|_| concrete && !no_reflect);
    let state = match &listed {
        _ if no_reflect => quote!(#ecs_root::__derive::Reflect::Never),
        Some(reflect) => quote!({
            #[allow(unused_imports)]
            use #reflect::{NotSerde as _, ViaSerde as _};
            (&&#reflect::Probe::<Self>::NEW).reflect()
        }),
        None => quote!(#ecs_root::__derive::Reflect::Unknown),
    };
    let described = if listed.is_some() || no_reflect || reflected_name.is_some() {
        let reflected_name = match reflected_name {
            Some(name) => quote!(::core::option::Option::Some(#name)),
            None => quote!(::core::option::Option::None),
        };
        // Not inlined: `World::register` calls it, which makes a C linker
        // take the object that also holds the list entry below.
        quote! {
            #[inline(never)]
            fn __described() -> #ecs_root::__derive::Described {
                #ecs_root::__derive::Described { name: #reflected_name, reflect: #state }
            }
        }
    } else {
        quote!()
    };
    let disables = disables.then(|| {
        quote!(
            const __DISABLES: bool = true;
        )
    });
    let entry = listed.map(|reflect| {
        quote! {
            #reflect::submit! { #reflect::DerivedComponent::of::<#name>() }
        }
    });
    Ok(quote! {
        impl #impl_generics #trait_path for #name #ty_generics #where_clause {
            #disables
            #body
            #snapshot
            #described
        }
        #entry
        #notes
    })
}

/// What `#[component(..)]` says.
#[derive(Default)]
struct Options {
    required: Vec<Required>,
    name: Option<syn::LitStr>,
    no_reflect: bool,
    /// For the engine's `Disabled` only: see `Component::__DISABLES`.
    disables: bool,
}

/// One entry of `requires(..)`: a component type, and its value if given.
struct Required {
    ty: syn::Type,
    value: Option<TokenStream2>,
}

/// Reads every `#[component(..)]`. Rejecting an unknown option keeps adding options later from breaking code
/// that spelled one out.
fn options(input: &DeriveInput) -> syn::Result<Options> {
    let mut options = Options::default();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("component")) {
        let syn::Meta::List(_) = &attr.meta else {
            return Err(syn::Error::new_spanned(
                attr,
                "`#[component]` needs an option, as in `#[component(requires(Transform))]`",
            ));
        };
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("requires") {
                let content;
                syn::parenthesized!(content in meta.input);
                while !content.is_empty() {
                    let ty: syn::Type = content.parse()?;
                    let value = if content.peek(syn::Token![=]) {
                        content.parse::<syn::Token![=]>()?;
                        let value = until_comma(&content)?;
                        if value.is_empty() {
                            return Err(content.error("expected a value after `=`"));
                        }
                        Some(value)
                    } else {
                        None
                    };
                    options.required.push(Required { ty, value });
                    if content.is_empty() {
                        break;
                    }
                    content.parse::<syn::Token![,]>()?;
                }
                return Ok(());
            }
            if meta.path.is_ident("no_reflect") {
                options.no_reflect = true;
                return Ok(());
            }
            if meta.path.is_ident("disables") {
                options.disables = true;
                return Ok(());
            }
            if meta.path.is_ident("name") {
                let name: syn::LitStr = meta.value()?.parse()?;
                if name.value().trim().is_empty() {
                    return Err(syn::Error::new_spanned(name, "a component's name can't be empty"));
                }
                if !input.generics.params.is_empty() {
                    return Err(syn::Error::new_spanned(
                        name,
                        "a generic type is a different component for each argument, so they can't share one \
                         name: name each with `ctx.world.reflect_as::<Type<Argument>>(\"..\")` in setup",
                    ));
                }
                options.name = Some(name);
                return Ok(());
            }
            let path = &meta.path;
            let option = quote!(#path).to_string().replace(' ', "");
            Err(syn::Error::new_spanned(
                &meta.path,
                format!("unknown component option `{option}`: `#[derive(Component)]` takes `requires(..)`, `name = \"..\"` and `no_reflect`"),
            ))
        })?;
    }
    Ok(options)
}

/// The tokens up to the next comma outside brackets (or the end).
fn until_comma(input: syn::parse::ParseStream) -> syn::Result<TokenStream2> {
    let mut tokens = TokenStream2::new();
    while !input.is_empty() && !input.peek(syn::Token![,]) {
        tokens.extend([input.parse::<proc_macro2::TokenTree>()?]);
    }
    Ok(tokens)
}

/// The paths of the `Component` trait and of `Requires` as the user's
/// crate sees them: through `ponko` if it depends on the engine (the
/// prelude's `Component`, its one documented path there, and
/// `ponko::ecs_core::Requires`), else `ponko_ecs::{Component, Requires}`,
/// under whatever name `Cargo.toml` gives them. Inside those crates
/// themselves the path starts with the crate's own name, which each crate
/// declares with `extern crate self as ..;`, so it also works in their
/// doctests and examples (where `crate` would name the doctest).
fn paths() -> Paths {
    for krate in ["ponko", "ponko_ecs"] {
        let (name, inside) = match crate_name(krate) {
            Some(Found::Itself) => (krate.to_string(), true),
            Some(Found::Name(name)) => (name, false),
            None => continue,
        };
        let name = Ident::new(&name, Span::call_site());
        // The crates below the engine put their types on the list of
        // `ponko_base`, which is the engine's.
        let notes = match crate_name("ponko_base") {
            Some(Found::Itself) => Some(quote!(::ponko_base::notes)),
            Some(Found::Name(name)) => {
                let name = Ident::new(&name, Span::call_site());
                Some(quote!(::#name::notes))
            }
            None => None,
        };
        if krate == "ponko" {
            // The engine reflects its own components itself, with the
            // features that use them (`Ctx::engine_world`, `.physics()`):
            // otherwise a game couldn't have a `Velocity` of its own. Its
            // tests and examples are crates like a game's.
            let engine = inside && std::env::var("CARGO_CRATE_NAME").is_ok_and(|name| name == "ponko");
            return Paths::through_ponko(&name, !engine);
        }
        return Paths {
            component: quote!(::#name::Component),
            requires: quote!(::#name::Requires),
            ecs: quote!(::#name),
            reflect: None,
            notes,
        };
    }
    // Neither is a direct dependency (a crate that re-exports the engine):
    // the engine's name is the best guess, and the error names the path.
    Paths::through_ponko(&Ident::new("ponko", Span::call_site()), true)
}

/// See [`paths`].
struct Paths {
    component: TokenStream2,
    requires: TokenStream2,
    /// What `ponko_ecs` is called.
    ecs: TokenStream2,
    /// The engine's support for components that reflect themselves; `None`
    /// where there is none.
    reflect: Option<TokenStream2>,
    /// The same for the notes on a type, which the engine's own have too, and
    /// those of the crates below it that use `ponko_base`.
    notes: Option<TokenStream2>,
}

impl Paths {
    fn through_ponko(name: &Ident, reflect: bool) -> Self {
        let support = quote!(::#name::reflect::__derive_reflect);
        Self {
            component: quote!(::#name::prelude::Component),
            requires: quote!(::#name::ecs_core::Requires),
            ecs: quote!(::#name::ecs_core),
            reflect: reflect.then(|| support.clone()),
            notes: Some(support),
        }
    }
}
