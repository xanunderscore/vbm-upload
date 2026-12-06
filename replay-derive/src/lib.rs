use darling::FromField;
use darling::FromMeta;
use darling::FromVariant;
use darling::{FromDeriveInput, ast};
use proc_macro2::TokenStream;
use quote::ToTokens;
use quote::quote;
use syn::DeriveInput;
use syn::Lit;
use syn::LitInt;
use syn::parse::Parse;

#[proc_macro_derive(ReplayOp, attributes(op))]
pub fn derive_op(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input: DeriveInput = syn::parse(input).unwrap();
    let receiver = ReplayOpStruct::from_derive_input(&input).unwrap();

    quote!(#receiver).into()
}

#[derive(Debug, FromDeriveInput)]
#[darling(attributes(op))]
struct ReplayOpStruct {
    ident: syn::Ident,
    generics: syn::Generics,
    data: ast::Data<(), ReplayOpField>,
    min_version: Option<i32>,
}

#[derive(Debug, FromField)]
#[darling(attributes(op))]
struct ReplayOpField {
    ident: Option<syn::Ident>,
    ty: syn::Type,
    since: Option<i32>,
    before: Option<i32>,
}

impl ToTokens for ReplayOpStruct {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let id = &self.ident;
        let gene = &self.generics;

        let named = self
            .data
            .as_struct()
            .and_then(|s| s.fields.get(0))
            .is_none_or(|f| f.ident.is_some());

        let fields = match self.data {
            ast::Data::Enum(_) => unreachable!(),
            ast::Data::Struct(ref fields) => fields.iter().map(|f| {
                let ty = &f.ty;

                let mut expr_body =
                    quote!(<#ty as crate::replay::ops::ReplayOp>::parse(parser).await?);

                    match (f.since, f.before) {
                        (Some(i1), Some(i2)) => {
                            expr_body = quote!(if parser.version >= #i1 && parser.version < #i2 { #expr_body } else { Default::default() });
                        },
                        (Some(i1), None) => {
                            expr_body =
                                quote!(if parser.version >= #i1 { #expr_body } else { Default::default() });
                        }
                        (None, Some(i2)) => {
                            expr_body =
                                quote!(if parser.version < #i2 { #expr_body } else { Default::default() });
                        }
                        _ => {}
                    }

                if let Some(ref id) = f.ident {
                    expr_body = quote!(#id: #expr_body)
                }

                expr_body
            }),
        };

        let guard = if let Some(m) = self.min_version {
            quote! {
                if parser.version < #m {
                    fail!("Sorry, {} is too old to parse.", parser.version)
                }
            }
        } else {
            Default::default()
        };

        let (e1, e2) = gene
            .params
            .iter()
            .map(|p| match p {
                syn::GenericParam::Lifetime(lifetime_param) => {
                    (quote!(#lifetime_param), quote!(#lifetime_param))
                }
                syn::GenericParam::Type(type_param) => (quote!(#type_param), quote!(#type_param)),
                syn::GenericParam::Const(const_param) => {
                    let id = &const_param.ident;
                    let c = &const_param.ty;
                    (quote!(const #id: #c), quote!(#id))
                }
            })
            .unzip::<_, _, Vec<TokenStream>, Vec<TokenStream>>();

        let ret = if named {
            quote!(Self { #(#fields),* })
        } else {
            quote!(Self(#(#fields),*))
        };

        tokens.extend(quote! {
            impl<#(#e1,)*> crate::replay::ops::ReplayOp for #id<#(#e2,)*> {
                async fn parse<R: tokio::io::AsyncRead + Unpin>(parser: &mut crate::replay::parser::ReplayParser<R>) -> Result<Self, crate::replay::classifier::ClassifierError> {
                    #guard

                    Ok(#ret)
                }
            }
        });
    }
}
