//! `#[derive(Resource)]`.

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::DeriveInput;

use crate::{notes, paths};

pub(crate) fn resource(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let Options {
        name,
        no_reflect,
        no_save,
        no_snapshot,
    } = options(input)?;
    let paths = paths();
    let Some(support) = paths.reflect.clone().or_else(|| paths.notes.clone()) else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`Resource` is for games made with the engine: this crate needs `ponko`, not `ponko_ecs` alone",
        ));
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "a generic type is a different resource for each argument, so it can't derive `Resource`: call \
             `ctx.world.reflect_resource::<Type<Argument>>()` and `ctx.world.snapshot_resource::<Type<Argument>>()` \
             in setup for those you use",
        ));
    }
    let notes = if no_reflect {
        quote!()
    } else {
        notes::notes(input, &support)?
    };
    let ty = &input.ident;
    let name = match name {
        Some(name) => quote!(::core::option::Option::Some(#name)),
        None => quote!(::core::option::Option::None),
    };
    // Serde's traits and `Clone` are noticed where the type is known, as with
    // a component. The entry in the engine's list is made at link time.
    Ok(quote! {
        #support::submit! {
            #support::DerivedResource::of::<#ty>(#support::ResourceWish {
                name: #name,
                no_reflect: #no_reflect,
                no_save: #no_save,
                no_snapshot: #no_snapshot,
                reflects: || {
                    #[allow(unused_imports)]
                    use #support::{NotSerdeResource as _, ViaSerdeResource as _};
                    (&&#support::ResourceProbe::<#ty>::NEW).reflect()
                },
                snapshots: || {
                    #[allow(unused_imports)]
                    use #support::{NotCloneResource as _, ViaCloneResource as _};
                    (&&#support::ResourceProbe::<#ty>::NEW).snapshot()
                },
            })
        }
        #notes
    })
}

/// What `#[resource(..)]` says.
#[derive(Default)]
struct Options {
    name: Option<syn::LitStr>,
    no_reflect: bool,
    no_save: bool,
    no_snapshot: bool,
}

fn options(input: &DeriveInput) -> syn::Result<Options> {
    let mut options = Options::default();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("resource")) {
        let syn::Meta::List(_) = &attr.meta else {
            return Err(syn::Error::new_spanned(
                attr,
                "`#[resource]` needs an option, as in `#[resource(no_save)]`",
            ));
        };
        attr.parse_nested_meta(|meta| {
            for (option, on) in [
                ("no_reflect", &mut options.no_reflect),
                ("no_save", &mut options.no_save),
                ("no_snapshot", &mut options.no_snapshot),
            ] {
                if meta.path.is_ident(option) {
                    *on = true;
                    return Ok(());
                }
            }
            if meta.path.is_ident("name") {
                let name: syn::LitStr = meta.value()?.parse()?;
                if name.value().trim().is_empty() {
                    return Err(syn::Error::new_spanned(name, "a resource's name can't be empty"));
                }
                options.name = Some(name);
                return Ok(());
            }
            let path = &meta.path;
            let option = quote!(#path).to_string().replace(' ', "");
            Err(syn::Error::new_spanned(
                path,
                format!(
                    "unknown resource option `{option}`: `#[derive(Resource)]` takes `name = \"..\"`, `no_save`, \
                     `no_reflect` and `no_snapshot`"
                ),
            ))
        })?;
    }
    Ok(options)
}
