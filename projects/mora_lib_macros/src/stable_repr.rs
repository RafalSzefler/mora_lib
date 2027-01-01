//! Implementation of the `#[stable_repr]` attribute.
//!
//! It is based on [`proc_macro2`], so that it can be tested outside of macros.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Attribute, Data, DeriveInput, Fields, Ident, Path, Type, parse::Parser, parse_quote};

/// Primitives that are always `StableRepr`, and so don't need a check. `()` and
/// `!` are handled separately, since these are not paths.
const WELL_KNOWN_TYPES: &[&str] = &[
    "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "i128", "u128", "f32", "f64", "bool", "isize", "usize",
];

/// Integer representations, allowed for enums only.
const ENUM_INT_REPRS: &[&str] = &["u8", "i8", "u32", "i32", "u64", "i64"];

/// Expands the attribute: adds `#[repr]` to the item, and implements `StableRepr`
/// for it. `attr` are arguments of the attribute.
pub fn stable_repr_impl(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let Args { root: prefix, repr } = Args::parse(attr)?;
    let mut input: DeriveInput = syn::parse2(item)?;

    let mut checks = FieldChecks::new(&prefix);
    match &input.data {
        Data::Struct(data) => {
            if is_enum_int_repr(&repr) {
                return Err(syn::Error::new_spanned(
                    &repr,
                    format!("`repr={repr}` is supported only for enums"),
                ));
            }
            checks.add(&[], &data.fields);
        }
        Data::Enum(data) => {
            if repr == "transparent" {
                return Err(syn::Error::new_spanned(
                    &repr,
                    "`repr=transparent` is supported only for structs",
                ));
            }
            for variant in &data.variants {
                checks.add(&variant.attrs, &variant.fields);
            }
        }
        Data::Union(data) => {
            return Err(syn::Error::new_spanned(
                data.union_token,
                "`#[stable_repr]` supports only structs and enums",
            ));
        }
    }
    let checks = checks.tokens;

    input.attrs.insert(0, parse_quote!(#[repr(#repr)]));

    // The same convention as in std derives: every type parameter has to
    // satisfy the trait.
    let mut generics = input.generics.clone();
    for param in generics.type_params_mut() {
        param.bounds.push(parse_quote!(#prefix::stable_repr::StableRepr));
    }
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let ident = &input.ident;

    Ok(quote! {
        #input

        #[automatically_derived]
        unsafe impl #impl_generics #prefix::stable_repr::StableRepr for #ident #ty_generics #where_clause {
            const CHECK: () = { #checks };
        }
    })
}

/// Arguments of the `#[stable_repr]` attribute.
struct Args {
    /// Path to `mora_lib`, `::mora_lib` by default.
    root: Path,
    /// `C` (the default), `transparent` (structs only) or one of
    /// `ENUM_INT_REPRS` (enums only).
    repr: Ident,
}

impl Args {
    /// Parses arguments, and fills missing ones with defaults.
    fn parse(attr: TokenStream) -> syn::Result<Self> {
        let mut root: Option<Path> = None;
        let mut repr: Option<Ident> = None;

        syn::meta::parser(|meta| {
            if meta.path.is_ident("root") {
                if root.is_some() {
                    return Err(meta.error("duplicate `root` argument"));
                }
                root = Some(meta.value()?.call(Path::parse_mod_style)?);
            } else if meta.path.is_ident("repr") {
                if repr.is_some() {
                    return Err(meta.error("duplicate `repr` argument"));
                }
                let value: Ident = meta.value()?.parse()?;
                if value != "C" && value != "transparent" && !is_enum_int_repr(&value) {
                    return Err(syn::Error::new_spanned(
                        value,
                        format!(
                            "expected `C`, `transparent` or one of `{}`",
                            ENUM_INT_REPRS.join("`, `")
                        ),
                    ));
                }
                repr = Some(value);
            } else {
                return Err(meta.error("unknown argument, expected `root` or `repr`"));
            }
            Ok(())
        })
        .parse2(attr)?;

        Ok(Self {
            root: root.unwrap_or_else(|| parse_quote!(::mora_lib)),
            repr: repr.unwrap_or_else(|| parse_quote!(C)),
        })
    }
}

/// Generates `is_stable_repr` calls for fields, without well known types
/// and duplicates.
struct FieldChecks<'a> {
    /// Path to `mora_lib`.
    prefix: &'a Path,
    /// Types are stored together with `#[cfg]`s they are under. Otherwise
    /// a disabled field could suppress the check of an enabled one.
    seen: HashSet<(Vec<&'a Attribute>, &'a Type)>,
    tokens: TokenStream,
}

impl<'a> FieldChecks<'a> {
    fn new(prefix: &'a Path) -> Self {
        Self {
            prefix,
            seen: HashSet::new(),
            tokens: TokenStream::new(),
        }
    }

    /// `parent_attrs` are the attributes of the enclosing enum variant, if any.
    fn add(&mut self, parent_attrs: &'a [Attribute], fields: &'a Fields) {
        for field in fields {
            let ty = &field.ty;
            if is_well_known(ty) {
                continue;
            }
            let cfgs: Vec<_> = cfg_attrs(parent_attrs).chain(cfg_attrs(&field.attrs)).collect();
            if self.seen.insert((cfgs.clone(), ty)) {
                let prefix = self.prefix;
                self.tokens
                    .extend(quote! { #(#cfgs)* #prefix::hidden::is_stable_repr::<#ty>(); });
            }
        }
    }
}

/// Returns `true` if it is one of [`ENUM_INT_REPRS`].
fn is_enum_int_repr(repr: &Ident) -> bool {
    ENUM_INT_REPRS.iter().any(|name| repr == name)
}

/// Returns `true` if the type doesn't need a check. See [`WELL_KNOWN_TYPES`].
fn is_well_known(ty: &Type) -> bool {
    match ty {
        // Types passed through `macro_rules!` are wrapped in invisible groups.
        Type::Group(group) => is_well_known(&group.elem),
        Type::Paren(paren) => is_well_known(&paren.elem),
        Type::Never(_) => true,
        Type::Tuple(tuple) => tuple.elems.is_empty(),
        Type::Path(path) if path.qself.is_none() => WELL_KNOWN_TYPES.iter().any(|name| path.path.is_ident(name)),
        _ => false,
    }
}

/// Attribute macros see items before `#[cfg]` on fields and variants is
/// evaluated, and so these have to be copied over to the generated checks.
fn cfg_attrs(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs.iter().filter(|attr| attr.path().is_ident("cfg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts generated `is_stable_repr` calls.
    fn count_checks(item: TokenStream) -> usize {
        let output = stable_repr_impl(TokenStream::new(), item).unwrap().to_string();
        output.matches("is_stable_repr").count()
    }

    fn parse_args(attr: TokenStream) -> syn::Result<(Path, String)> {
        Args::parse(attr).map(|args| (args.root, args.repr.to_string()))
    }

    #[test]
    fn valid_args_are_accepted() {
        let default = (parse_quote!(::mora_lib), "C".to_owned());
        assert_eq!(parse_args(quote! {}).unwrap(), default);
        assert_eq!(parse_args(quote! { root = ::mora_lib, repr = C }).unwrap(), default);
        assert_eq!(
            parse_args(quote! { repr = transparent, root = crate, }).unwrap(),
            (parse_quote!(crate), "transparent".to_owned())
        );
    }

    #[test]
    fn invalid_args_are_rejected() {
        for attr in [
            quote! { crate },
            quote! { root },
            quote! { repr = packed },
            quote! { repr = u128 },
            quote! { repr = C, repr = C },
            quote! { root = crate, root = crate },
            quote! { other = C },
        ] {
            assert!(parse_args(attr.clone()).is_err(), "{attr}");
        }
    }

    #[test]
    fn int_reprs_are_allowed_only_for_enums() {
        for name in ENUM_INT_REPRS {
            let repr: Ident = syn::parse_str(name).unwrap();
            let output = stable_repr_impl(quote! { repr = #repr }, quote! { enum E { A } }).unwrap();
            assert!(output.to_string().starts_with(&quote! { #[repr(#repr)] }.to_string()));
            assert!(stable_repr_impl(quote! { repr = #repr }, quote! { struct S(u8); }).is_err());
        }
    }

    #[test]
    fn transparent_is_allowed_only_for_structs() {
        assert!(stable_repr_impl(quote! { repr = transparent }, quote! { struct S(u8); }).is_ok());
        assert!(stable_repr_impl(quote! { repr = transparent }, quote! { enum E { A(u8) } }).is_err());
    }

    #[test]
    fn well_known_types_are_ignored() {
        let types = WELL_KNOWN_TYPES
            .iter()
            .map(|name| syn::parse_str::<Type>(name).unwrap());
        assert_eq!(count_checks(quote! { struct S(#(#types,)* (), !, (u8)); }), 0);
    }

    #[test]
    fn other_types_are_checked() {
        assert_eq!(count_checks(quote! { struct S(Foo, foo::u8, [u8; 2], (u8,)); }), 4);
    }

    #[test]
    fn duplicates_are_ignored() {
        assert_eq!(count_checks(quote! { struct S(Foo, Bar, Foo); }), 2);
        assert_eq!(count_checks(quote! { enum E { A(Foo, Bar), B { x: Foo } } }), 2);
    }

    #[test]
    fn types_under_different_cfgs_are_not_duplicates() {
        assert_eq!(count_checks(quote! { struct S(#[cfg(a)] Foo, Foo, #[cfg(a)] Foo); }), 2);
        assert_eq!(count_checks(quote! { enum E { #[cfg(a)] A(Foo), B(Foo) } }), 2);
    }
}
