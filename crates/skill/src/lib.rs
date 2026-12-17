//! `#[derive(Skill)]`: turns the skill enum of an agent into the skill list, the tool schemas and
//! the tool dispatch.
//!
//! * the doc comment of a variant is the skill description the orchestrator sees;
//! * `#[skill(prompt = ..)]` adds rules for the skill's own model;
//! * `#[tool(name, description, action, no_action)]` declares a tool; the handler is
//!   `handle_<name>(tx, ToolQuery<<Name>Action>)` in the module named after the variant.

use proc_macro::TokenStream;
use quote::quote;
use syn::{
    Attribute, Data, DeriveInput, Expr, Ident, LitStr, Meta, Token, parse_macro_input,
    punctuated::Punctuated,
};

struct ToolMeta {
    name: LitStr,
    /// A string literal, a constant or a call that gives the description.
    description: Expr,
    handler: Ident,
    action_type: proc_macro2::TokenStream,
    no_action: bool,
}

struct SkillMeta {
    module: Ident,
    description: String,
    /// A string literal, a constant, or a `format!(...)` expression.
    prompt: Option<Expr>,
    tools: Vec<ToolMeta>,
}

fn to_snake_case_lower(ident: &Ident) -> String {
    let raw = ident.to_string();
    let mut out = String::with_capacity(raw.len() + 4);
    for (i, ch) in raw.chars().enumerate() {
        if ch.is_uppercase() {
            if i != 0 {
                out.push('_');
            }
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        } else {
            out.push(ch.to_lowercase().next().unwrap_or(ch));
        }
    }
    out
}

fn extract_doc_description(attrs: &[Attribute]) -> String {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| {
            if let Meta::NameValue(nv) = &attr.meta {
                if let Expr::Lit(expr_lit) = &nv.value {
                    if let syn::Lit::Str(s) = &expr_lit.lit {
                        return Some(s.value().trim().to_string());
                    }
                }
            }
            None
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[proc_macro_derive(Skill, attributes(skill, tool))]
pub fn derive_agent_skill(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand_derive_skill(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn expand_derive_skill(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let enum_name = &input.ident;

    let Data::Enum(data_enum) = input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`Skill` can only be derived for enums",
        ));
    };

    let mut skills_list_arms = Vec::new();
    let mut tools_list_arms = Vec::new();
    let mut tool_call_arms = Vec::new();

    for variant in data_enum.variants {
        let variant_name = &variant.ident;
        let meta = parse_variant_attributes(variant_name, &variant.attrs)?;
        let module = meta.module;

        let base_prompt = format!(
            "Your domain responsibility: {}.\n\
            If the user request cannot be fulfilled within your tools domain, immediately report that you cannot perform it — do NOT execute random or unrelated functions.",
            meta.description
        );

        let final_prompt_expr = match meta.prompt {
            Some(prompt_expr) => quote! {
                {
                    let extra = #prompt_expr;
                    if extra.trim().is_empty() {
                        #base_prompt.to_string()
                    } else {
                        format!("{}\n\n{}", #base_prompt, extra)
                    }
                }
            },
            None => quote! {
                #base_prompt.to_string()
            },
        };

        let description = meta.description;

        // 1. Forming skills_list()
        skills_list_arms.push(quote! {
            ::osy_share::Skill::new(
                str!(#enum_name::#variant_name),
                #description,
                #final_prompt_expr,
            )
        });

        // 2. Generating tools_list()
        let mut tool_typed_tokens = Vec::new();
        let mut tool_match_arms = Vec::new();

        for tool in meta.tools {
            let tool_name_str = tool.name;
            let tool_desc = tool.description;
            let handler_fn = tool.handler;
            let action_type = tool.action_type;
            let no_action = tool.no_action;

            let tool_constructor = if no_action {
                quote! {
                    Tool::new(
                        #tool_name_str,
                        #tool_desc,
                    )
                }
            } else {
                quote! {
                    Tool::typed::<#action_type>(
                        #tool_name_str,
                        #tool_desc,
                    )
                }
            };

            tool_typed_tokens.push(tool_constructor);

            if no_action {
                tool_match_arms.push(quote! {
                    #tool_name_str => #module::#handler_fn(tx.clone()).await,
                });
            } else {
                tool_match_arms.push(quote! {
                    #tool_name_str => #module::#handler_fn(tx.clone(), payload.parse_payload()?).await,
                });
            }
        }

        tools_list_arms.push(quote! {
            Self::#variant_name => vec![
                #(#tool_typed_tokens,)*
            ],
        });

        tool_call_arms.push(quote! {
            Self::#variant_name => match tool.trim() {
                #(#tool_match_arms)*
                _ => Err(Error::UnknownTool(tool).into()),
            },
        });
    }

    Ok(quote! {
        impl #enum_name {
            pub fn skills_list() -> Vec<::osy_share::Skill> {
                vec![
                    #(#skills_list_arms,)*
                ]
            }
        }

        impl ::osy_share::SkillExt for #enum_name {
            fn tools_list(&self) -> Vec<Tool> {
                match self {
                    #(#tools_list_arms)*
                }
            }

            async fn tool_call(&self, tx: Sender<Bytes>, tool: String, payload: ::osy_share::ToolQuery<::serde_json::Value>) -> Result<()> {
                match self {
                    #(#tool_call_arms)*
                }
            }
        }
    })
}

fn parse_variant_attributes(variant_name: &Ident, attrs: &[Attribute]) -> syn::Result<SkillMeta> {
    let module_str = to_snake_case_lower(variant_name);
    let module_ident = Ident::new(&module_str, variant_name.span());
    let description = extract_doc_description(attrs);

    let mut meta = SkillMeta {
        module: module_ident.clone(),
        description,
        prompt: None,
        tools: Vec::new(),
    };

    for attr in attrs {
        if attr.path().is_ident("skill") {
            let nested = attr
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .map_err(|err| {
                    syn::Error::new_spanned(
                        attr,
                        format!(
                            "Failed to parse `#[skill(...)]` on variant `{variant_name}`: {err}"
                        ),
                    )
                })?;

            for item in nested {
                match item {
                    Meta::NameValue(nv) if nv.path.is_ident("prompt") => {
                        meta.prompt = Some(nv.value.clone());
                    }
                    other => {
                        return Err(syn::Error::new_spanned(
                            other,
                            "Unknown or malformed item in `#[skill(...)]`",
                        ));
                    }
                }
            }
        } else if attr.path().is_ident("tool") {
            let nested = attr
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .map_err(|err| {
                    syn::Error::new_spanned(
                        attr,
                        format!(
                            "Failed to parse `#[tool(...)]` on variant `{variant_name}`: {err}"
                        ),
                    )
                })?;

            let mut tool_name: Option<LitStr> = None;
            let mut tool_desc: Option<Expr> = None;
            let mut explicit_action: Option<LitStr> = None;
            let mut no_action = false;
            let mut errors: Option<syn::Error> = None;

            let mut push_err = |err: syn::Error| match &mut errors {
                Some(existing) => existing.combine(err),
                None => errors = Some(err),
            };

            for item in nested {
                match item {
                    Meta::NameValue(nv) if nv.path.is_ident("name") => {
                        if let Expr::Lit(expr_lit) = &nv.value {
                            if let syn::Lit::Str(s) = &expr_lit.lit {
                                tool_name = Some(s.clone());
                                continue;
                            }
                        }
                        push_err(syn::Error::new_spanned(
                            &nv.value,
                            "`name` in `#[tool(...)]` must be a string literal",
                        ));
                    }
                    Meta::NameValue(nv) if nv.path.is_ident("description") => {
                        // a literal, a constant or a call
                        tool_desc = Some(nv.value.clone());
                    }
                    Meta::NameValue(nv) if nv.path.is_ident("action") => {
                        if let Expr::Lit(expr_lit) = &nv.value {
                            if let syn::Lit::Str(s) = &expr_lit.lit {
                                explicit_action = Some(s.clone());
                                continue;
                            }
                        }
                        push_err(syn::Error::new_spanned(
                            &nv.value,
                            "`action` in `#[tool(...)]` must be a string literal",
                        ));
                    }
                    Meta::Path(path) if path.is_ident("no_action") => {
                        no_action = true;
                    }
                    other => {
                        push_err(syn::Error::new_spanned(
                            other,
                            "Unknown or malformed item in `#[tool(...)]`",
                        ));
                    }
                }
            }

            if let Some(err) = errors {
                return Err(err);
            }

            let name_lit = tool_name.ok_or_else(|| {
                syn::Error::new_spanned(attr, "Tool `name` is required in `#[tool(...)]`")
            })?;
            let desc_lit = tool_desc.ok_or_else(|| {
                syn::Error::new_spanned(attr, "Tool `description` is required in `#[tool(...)]`")
            })?;

            let raw_name = name_lit.value();
            let handler_name = format!("handle_{}", raw_name);
            let handler = Ident::new(&handler_name, name_lit.span());

            let action_type = if let Some(custom_action) = explicit_action {
                let parsed_path: syn::Path = custom_action.parse().map_err(|_| {
                    syn::Error::new_spanned(
                        &custom_action,
                        format!("Invalid action path string: `{}`", custom_action.value()),
                    )
                })?;
                quote! { #parsed_path }
            } else {
                let pascal_name: String = raw_name
                    .split('_')
                    .map(|part| {
                        let mut c = part.chars();
                        match c.next() {
                            None => String::new(),
                            Some(f) => f.to_uppercase().chain(c).collect(),
                        }
                    })
                    .collect();

                let struct_name = format!("{}Action", pascal_name);
                let struct_ident = Ident::new(&struct_name, name_lit.span());
                quote! { #module_ident::#struct_ident }
            };

            meta.tools.push(ToolMeta {
                name: name_lit,
                description: desc_lit,
                handler,
                action_type,
                no_action,
            });
        }
    }

    Ok(meta)
}
