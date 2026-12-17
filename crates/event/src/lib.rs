//! The `event!` macro: sends an `Event` from an agent handler to the kernel.
//!
//! * `event!(Answer("text {x}"))`: a formatted event (the variants of `osy_share::Event`);
//! * `event!(Dialog::confirm(..), 60)`: sends a `Dialog` and waits for the answer (the timeout is
//!   seconds or a `Duration`); an optional third argument is the response type: `event!(dialog, 60, String)`.
//!
//! The macro expects the channel `tx: Sender<Bytes>` in scope.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Ident, LitStr, Result, Token, Type, braced, parenthesized};

enum EventPayload {
    /// Unit variant: `Finish`, etc.
    Unit(Ident),
    /// Tuple-like or formatted variant:
    /// - `Thinking("Hello {}", name)` -> `::osy_share::Event::Thinking(format!("Hello {}", name))`
    /// - `Thinking(Thinking::new())` -> `::osy_share::Event::Thinking(Thinking::new())`
    /// - `Variant(a, b)` -> `::osy_share::Event::Variant(a, b)`
    EventExpr(TokenStream2),
    /// Arbitrary expression (e.g., `Dialog::Script { ... }`, `Dialog::script(...)`, or local variable).
    RawExpr(Expr),
}

struct EventInput {
    payload: EventPayload,
    timeout: Option<Expr>,
    response_type: Option<Type>,
}

impl Parse for EventInput {
    fn parse(input: ParseStream) -> Result<Self> {
        let payload = parse_payload(input)?;

        // Consume optional trailing comma when there are no further arguments
        if input.peek(Token![,]) && input.peek2(syn::parse::End) {
            let _trailing: Token![,] = input.parse()?;
            return Ok(Self {
                payload,
                timeout: None,
                response_type: None,
            });
        }

        let (timeout, response_type) = if input.peek(Token![,]) {
            let _comma: Token![,] = input.parse()?;
            let timeout_expr: Expr = input.parse()?;

            // Consume optional trailing comma after timeout
            if input.peek(Token![,]) && input.peek2(syn::parse::End) {
                let _trailing: Token![,] = input.parse()?;
                (Some(timeout_expr), None)
            } else if input.peek(Token![,]) {
                let _comma2: Token![,] = input.parse()?;
                let resp_ty: Type = input.parse()?;
                // Consume optional trailing comma after response type
                if input.peek(Token![,]) {
                    let _trailing2: Token![,] = input.parse()?;
                }
                (Some(timeout_expr), Some(resp_ty))
            } else {
                (Some(timeout_expr), None)
            }
        } else {
            (None, None)
        };

        Ok(Self {
            payload,
            timeout,
            response_type,
        })
    }
}

fn parse_payload(input: ParseStream) -> Result<EventPayload> {
    // If the first identifier is followed by `::` (e.g., `Dialog::Script { ... }` or `Dialog::script(...)`),
    // parse the entire construct as a standard expression.
    if input.peek(Ident) && input.peek2(Token![::]) {
        let expr: Expr = input.parse()?;
        return Ok(EventPayload::RawExpr(expr));
    }

    // If the input starts with an `Event` variant identifier (e.g., `Thinking`, `Usage`, `Finish`)
    if input.peek(Ident) {
        let variant: Ident = input.parse()?;

        if input.peek(syn::token::Paren) {
            let content;
            parenthesized!(content in input);
            let inner = parse_paren_content(&content)?;
            return Ok(EventPayload::EventExpr(quote! {
                ::osy_share::Event::#variant(#inner)
            }));
        } else if input.peek(syn::token::Brace) {
            let content;
            braced!(content in input);
            let fields: TokenStream2 = content.parse()?;
            return Ok(EventPayload::EventExpr(quote! {
                ::osy_share::Event::#variant { #fields }
            }));
        } else {
            return Ok(EventPayload::Unit(variant));
        }
    }

    // Any other expression (e.g., a local variable `dialog` or a constructor call `make_dialog()`)
    let expr: Expr = input.parse()?;
    Ok(EventPayload::RawExpr(expr))
}

fn parse_paren_content(content: ParseStream) -> Result<TokenStream2> {
    // Recognize `format!`-style arguments: `"template", arg1, arg2, ...`
    if content.peek(LitStr) {
        let lit: LitStr = content.parse()?;
        if content.peek(Token![,]) {
            let _comma: Token![,] = content.parse()?;
            // `parse_terminated` naturally accepts a trailing comma
            let args: Punctuated<Expr, Token![,]> =
                content.parse_terminated(Expr::parse, Token![,])?;
            if content.is_empty() {
                return Ok(quote! { format!(#lit, #args) });
            }
        } else if content.is_empty() {
            return Ok(quote! { format!(#lit) });
        }
    }

    // Pass any other single expression or comma-separated arguments through as-is
    let exprs: Punctuated<Expr, Token![,]> = content.parse_terminated(Expr::parse, Token![,])?;
    if !content.is_empty() {
        let rest: TokenStream2 = content.parse()?;
        return Ok(quote! { #exprs #rest });
    }

    Ok(quote! { #exprs })
}

fn expand_dispatch(
    expr: TokenStream2,
    timeout_expr: Expr,
    response_type: Option<Type>,
) -> TokenStream2 {
    // Call `.dispatch::<T>(&tx, timeout)` when a response type `T` is specified,
    // or `.dispatch(&tx, timeout)` to let Rust infer `T` from context.
    let dispatch_call = match response_type {
        Some(ty) => quote! {
            (#expr)
                .dispatch::<#ty>(&tx, IntoDialogTimeout::into_dialog_timeout(#timeout_expr))
                .await
        },
        None => quote! {
            (#expr)
                .dispatch(&tx, IntoDialogTimeout::into_dialog_timeout(#timeout_expr))
                .await
        },
    };

    quote! {
        {
            trait IntoDialogTimeout {
                fn into_dialog_timeout(self) -> ::std::time::Duration;
            }
            impl IntoDialogTimeout for ::std::time::Duration {
                fn into_dialog_timeout(self) -> ::std::time::Duration {
                    self
                }
            }
            impl IntoDialogTimeout for u64 {
                fn into_dialog_timeout(self) -> ::std::time::Duration {
                    ::std::time::Duration::from_secs(self)
                }
            }
            #dispatch_call
        }
    }
}

#[proc_macro]
pub fn event(input: TokenStream) -> TokenStream {
    let EventInput {
        payload,
        timeout,
        response_type,
    } = match syn::parse::<EventInput>(input) {
        Ok(parsed) => parsed,
        Err(err) => return err.to_compile_error().into(),
    };

    let expanded = match (payload, timeout, response_type) {
        (EventPayload::Unit(variant), None, None) => quote! {
            tx.send(::pearce::Bytes::from(::osy_share::Event::#variant)).await
        },
        (EventPayload::EventExpr(expr), None, None) => quote! {
            tx.send(::pearce::Bytes::from(#expr)).await
        },
        (EventPayload::RawExpr(expr), None, None) => quote! {
            tx.send(::pearce::Bytes::from(#expr)).await
        },
        (EventPayload::Unit(_), Some(timeout_expr), _) => syn::Error::new_spanned(
            timeout_expr,
            "unit event variants do not support a dialog timeout argument",
        )
        .to_compile_error(),
        (_, None, Some(ty)) => syn::Error::new_spanned(
            ty,
            "response type argument requires a dialog timeout argument",
        )
        .to_compile_error(),
        (EventPayload::EventExpr(expr), Some(timeout_expr), resp_ty) => {
            expand_dispatch(expr, timeout_expr, resp_ty)
        }
        (EventPayload::RawExpr(expr), Some(timeout_expr), resp_ty) => {
            expand_dispatch(quote! { #expr }, timeout_expr, resp_ty)
        }
    };

    expanded.into()
}
