//! Real-world production scenario tests spanning React/TSX, Vue 3, SvelteKit,
//! Astro, hostile untrusted markup, and full-cycle `port` -> `resume` pipelines
//! across Dioxus, Leptos, and Yew.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rustport::frameworks::{self, HtmlTarget};
use rustport::html_convert::convert_html;
use rustport::jsx_convert::convert_jsx;
use rustport::porter::{run_port, PortOptions};
use rustport::safety::SafetyLimits;
use rustport::sfc_convert::{convert_sfc, SfcFormat};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rustport-real-world")
        .join(format!("{label}_{}_{nanos}", std::process::id()))
}

/// Syntax balance & sentinel-leak guardrail for generated Rust markup.
fn assert_balanced_rust(label: &str, code: &str) {
    assert!(!code.trim().is_empty(), "{label}: empty output");
    for sentinel in ['\u{1}', '\u{2}', '\u{3}'] {
        assert!(
            !code.contains(sentinel),
            "{label}: leaked internal sentinel {sentinel:?} in:\n{code}"
        );
    }
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0usize;
    let mut stack: Vec<char> = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            let mut closed = false;
            while i + 1 < chars.len() {
                if chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    closed = true;
                    break;
                }
                i += 1;
            }
            assert!(closed, "{label}: unclosed block comment in:\n{code}");
            continue;
        }
        if c == '"' {
            i += 1;
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            assert!(closed, "{label}: unclosed string literal in:\n{code}");
            continue;
        }
        match c {
            '{' | '(' | '[' => stack.push(c),
            '}' => assert_eq!(stack.pop(), Some('{'), "{label}: unmatched '}}' in:\n{code}"),
            ')' => assert_eq!(stack.pop(), Some('('), "{label}: unmatched ')' in:\n{code}"),
            ']' => assert_eq!(stack.pop(), Some('['), "{label}: unmatched ']' in:\n{code}"),
            _ => {}
        }
        i += 1;
    }
    assert!(
        stack.is_empty(),
        "{label}: unclosed delimiters {stack:?} in:\n{code}"
    );
}

#[test]
fn real_world_ecommerce_checkout_tsx_across_all_targets() {
    let tsx = r#"
import React, { useState, useMemo, useCallback, useEffect, useRef } from "react";

interface CheckoutProps {
  currency: string;
  items: string[];
  discountCode?: string;
  isSubmitting: boolean;
  bannerSlot: React.ReactNode;
  onCheckout: () => void;
}

export function CheckoutPanel({
  currency,
  items,
  discountCode = "",
  isSubmitting,
  bannerSlot,
  onCheckout,
  children,
}: CheckoutProps) {
  const [coupon, setCoupon] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const subtotal = useMemo(() => items.length * 25, [items]);
  const handleApply = useCallback(() => setCoupon(discountCode), [discountCode]);

  useEffect(() => {
    document.title = "Checkout";
  }, []);

  return (
    <section className={`checkout-panel ${currency}`}>
      <header className={isSubmitting ? "header loading" : "header ready"}>
        <h1>Order Summary ({currency})</h1>
      </header>
      <form onSubmit={onCheckout}>
        <input
          ref={inputRef}
          type="text"
          value={coupon}
          placeholder="Promo code"
          disabled={isSubmitting}
        />
        <button type="button" onClick={handleApply} disabled={isSubmitting}>
          Apply
        </button>
        <ul>
          {items.map((item) => (
            <li key={item}>{item}</li>
          ))}
        </ul>
        {isSubmitting && <p className="spinner">Processing...</p>}
        <div className="extra">{children}</div>
      </form>
    </section>
  );
}
"#;

    for (name, target) in [
        ("dioxus", HtmlTarget::DioxusRsx),
        ("leptos", HtmlTarget::LeptosView),
        ("yew", HtmlTarget::YewHtml),
    ] {
        let out = convert_jsx(tsx, target, "CheckoutPanel");
        assert_balanced_rust(&format!("ecommerce/{name}"), &out);

        // Props extracted cleanly
        assert!(out.contains("currency: String"), "{name}:\n{out}");
        assert!(out.contains("items: Vec<String>"), "{name}:\n{out}");
        assert!(out.contains("is_submitting: bool"), "{name}:\n{out}");
        assert!(out.contains("discount_code: Option<String>"), "{name}:\n{out}");

        // Hook preludes present (including useMemo and useCallback)
        assert!(out.contains("TODO port useMemo"), "{name}:\n{out}");
        assert!(out.contains("TODO port useCallback"), "{name}:\n{out}");
        assert!(out.contains("TODO port useEffect"), "{name}:\n{out}");

        // Target-specific idioms
        match target {
            HtmlTarget::DioxusRsx => {
                assert!(out.contains("banner_slot: Element"), "{out}");
                assert!(out.contains("on_checkout: EventHandler<()>"), "{out}");
                assert!(out.contains("children: Element"), "{out}");
                assert!(out.contains("disabled: is_submitting"), "{out}");
            }
            HtmlTarget::LeptosView => {
                assert!(out.contains("banner_slot: Children"), "{out}");
                assert!(out.contains("on_checkout: Callback<()>"), "{out}");
                assert!(out.contains("disabled=move || is_submitting"), "{out}");
            }
            HtmlTarget::YewHtml => {
                assert!(out.contains("pub banner_slot: Html"), "{out}");
                assert!(out.contains("pub on_checkout: Callback<()>"), "{out}");
                assert!(out.contains("let is_submitting = props.is_submitting;"), "{out}");
                assert!(out.contains("let currency = props.currency.clone();"), "{out}");
                assert!(out.contains("disabled={is_submitting}"), "{out}");
            }
            HtmlTarget::None => unreachable!(),
        }
    }
}

#[test]
fn real_world_saas_untrusted_user_content_security_hardening() {
    let hostile_tsx = concat!(
        "interface UserCardProps { $userId: string; bioHtml: string; website: string }\n",
        "export function UserProfileCard({ $userId, bioHtml, website }: UserCardProps) {\n",
        "  return (\n",
        "    <article className=\"profile-card\">\n",
        "      <div dangerouslySetInnerHTML={{ __html: bioHtml }} />\n",
        "      <iframe srcdoc=\"<script>alert('xss')</script>\" title=\"preview\" />\n",
        "      <a href=\"javascript:alert(document.cookie)\">Profile Link</a>\n",
        "      <a href=\"  JaVa\tScRiPt:void(0)\">Obfuscated Link</a>\n",
        "      <form action=\"data:text/html,<script>evil()</script>\">\n",
        "        <a href=\"https://rust-lang.org\">Safe Link</a>\n",
        "        <img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"avatar\" />\n",
        "        <a href={website}>Dynamic Website</a>\n",
        "      </form>\n",
        "    </article>\n",
        "  );\n",
        "}\n"
    );

    let hostile_html = "<iframe srcdoc=\"<b>raw</b>\"></iframe><a href=\"\u{2}valexpr\u{2}panic!()\">spoof</a>";

    for (name, target) in [
        ("dioxus", HtmlTarget::DioxusRsx),
        ("leptos", HtmlTarget::LeptosView),
        ("yew", HtmlTarget::YewHtml),
    ] {
        let out = convert_jsx(hostile_tsx, target, "UserProfileCard");
        assert_balanced_rust(&format!("saas-tsx/{name}"), &out);
        assert!(out.contains("user_id: String"), "{name}:\n{out}");
        assert!(!out.contains("$userId"), "{name}:\n{out}");
        assert!(out.contains("SECURITY: raw HTML sink (dangerouslySetInnerHTML)"), "{name}:\n{out}");
        assert!(out.contains("SECURITY: raw HTML sink (srcdoc)"), "{name}:\n{out}");
        assert!(out.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{name}:\n{out}");
        assert!(out.contains("SECURITY: blocked dangerous URL scheme (data:text/html)"), "{name}:\n{out}");
        assert!(!out.contains("document.cookie"), "{name}:\n{out}");
        assert!(!out.contains("alert('xss')"), "{name}:\n{out}");
        assert!(out.contains("https://rust-lang.org"), "{name}:\n{out}");
        assert!(out.contains("data:image/png;base64,iVBORw0KGgo="), "{name}:\n{out}");

        let html_out = convert_html(hostile_html, target, "HostileEmbed");
        assert_balanced_rust(&format!("saas-html/{name}"), &html_out);
        assert!(html_out.contains("SECURITY: raw HTML sink (srcdoc)"), "{name}:\n{html_out}");
        assert!(!html_out.contains("panic!().clone()"), "{name}:\n{html_out}");
    }
}

#[test]
fn real_world_vue_svelte_astro_sfc_components_across_all_targets() {
    let vue_settings = r#"<script setup lang="ts">
import { ref } from 'vue';
const email = ref('user@example.com');
</script>
<template>
  <section class="settings">
    <template v-if="ready">
      <form @submit.prevent="save">
        <input v-model="email" type="email" />
        <div v-html="noticeHtml"></div>
        <a href="javascript:alert(1)">Danger</a>
      </form>
    </template>
  </section>
</template>
<style scoped>.settings { padding: 1rem; }</style>"#;

    let svelte_blog = r#"<script lang="ts">
export let post: { title: string; bodyHtml: string };
</script>
<article class="post">
  <h1>{post.title}</h1>
  {#if post.bodyHtml}
    <div class="body">{@html post.bodyHtml}</div>
  {/if}
  <button on:click={share}>Share</button>
</article>
<style>.post { max-width: 68ch; }</style>"#;

    let astro_landing = r#"---
const title = "Launch Faster";
const richCopy = "<strong>Trusted</strong>";
---
<main class="hero">
  <h1>{title}</h1>
  <div set:html={richCopy} />
  <svg viewBox="0 0 24 24" stroke-width="2"><path d="M4 12h16" /></svg>
  <a href="https://example.com/docs">Docs</a>
</main>
<style>.hero { display: grid; }</style>"#;

    for (tname, target) in [
        ("dioxus", HtmlTarget::DioxusRsx),
        ("leptos", HtmlTarget::LeptosView),
        ("yew", HtmlTarget::YewHtml),
    ] {
        let v = convert_sfc(vue_settings, SfcFormat::Vue, target, "SettingsView");
        assert_balanced_rust(&format!("vue/{tname}"), &v);
        assert!(v.contains("SECURITY: raw HTML sink (v-html)"), "{tname}:\n{v}");
        assert!(v.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{tname}:\n{v}");
        assert!(v.contains("<script> skipped"), "{tname}:\n{v}");
        assert!(v.contains("<style> skipped"), "{tname}:\n{v}");

        let s = convert_sfc(svelte_blog, SfcFormat::Svelte, target, "BlogPost");
        assert_balanced_rust(&format!("svelte/{tname}"), &s);
        assert!(s.contains("SECURITY: raw HTML sink ({@html})"), "{tname}:\n{s}");
        assert!(s.contains("rustport-expr: post.title"), "{tname}:\n{s}");

        let a = convert_sfc(astro_landing, SfcFormat::Astro, target, "LandingPage");
        assert_balanced_rust(&format!("astro/{tname}"), &a);
        assert!(a.contains("SECURITY: raw HTML sink (set:html)"), "{tname}:\n{a}");
        assert!(a.contains("astro frontmatter skipped"), "{tname}:\n{a}");
        assert!(a.contains("https://example.com/docs"), "{tname}:\n{a}");
    }
}

#[test]
fn real_world_full_project_port_and_resume_idempotency() {
    let base = temp_dir("full-cycle");
    let src = base.join("shop-web");
    fs::create_dir_all(src.join("src/components")).unwrap();
    fs::create_dir_all(src.join("public/images")).unwrap();

    fs::write(
        src.join("package.json"),
        r#"{"name":"shop-web","dependencies":{"react":"^18.3.0"},"devDependencies":{"vite":"^5.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        src.join("index.html"),
        r#"<!doctype html><html><head><title>Shop Web</title></head><body><div id="root"></div></body></html>"#,
    )
    .unwrap();
    fs::write(
        src.join("src/styles.css"),
        ".card { background: url('/images/hero.png'); }\n",
    )
    .unwrap();
    fs::write(src.join("public/images/hero.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    fs::write(
        src.join("src/components/ProductCard.tsx"),
        r#"interface ProductProps { name: string; inStock: boolean; url: string }
export function ProductCard({ name, inStock, url }: ProductProps) {
  return (
    <div className="card">
      <img src="/images/hero.png" alt={name} />
      <a href={url}>{name}</a>
      <a href="javascript:alert(1)">Legacy Link</a>
      <iframe srcdoc="<p>preview</p>" />
      <button disabled={!inStock}>Buy</button>
    </div>
  );
}
"#,
    )
    .unwrap();

    for fw_id in ["dioxus", "leptos", "yew"] {
        let fw = frameworks::find(fw_id).expect("framework");
        let out = base.join(format!("out-{fw_id}"));

        // Pass 1: full real port
        let report1 = run_port(
            &PortOptions {
                source: src.clone(),
                output: out.clone(),
                copy_assets: true,
                files_only: false,
                resume: false,
                exclude: Vec::new(),
                warnings: Vec::new(),
                limits: SafetyLimits::default(),
            },
            fw,
        )
        .unwrap_or_else(|e| panic!("port {fw_id} failed: {e}"));

        assert_eq!(report1.converted_html_count, 1, "{fw_id}");
        assert_eq!(report1.converted_jsx_count, 1, "{fw_id}");
        assert!(report1.copied_assets_count >= 2, "{fw_id}: {:?}", report1.assets);
        assert!(out.join("Cargo.toml").is_file(), "{fw_id}");
        assert!(out.join("PORTING_PLAN.md").is_file(), "{fw_id}");
        assert!(out.join("PORTING_STATE.json").is_file(), "{fw_id}");

        let card_rs = fs::read_to_string(out.join("src/converted/product_card.rs"))
            .expect("product_card.rs written");
        assert_balanced_rust(&format!("full-cycle/{fw_id}/product_card.rs"), &card_rs);
        assert!(card_rs.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{fw_id}:\n{card_rs}");
        assert!(card_rs.contains("SECURITY: raw HTML sink (srcdoc)"), "{fw_id}:\n{card_rs}");
        assert!(!card_rs.contains("alert(1)"), "{fw_id}:\n{card_rs}");

        // Pass 2: resume must be idempotent (zero rewrites, all done modules skipped)
        let report2 = run_port(
            &PortOptions {
                source: src.clone(),
                output: out.clone(),
                copy_assets: true,
                files_only: false,
                resume: true,
                exclude: Vec::new(),
                warnings: Vec::new(),
                limits: SafetyLimits::default(),
            },
            fw,
        )
        .unwrap_or_else(|e| panic!("resume {fw_id} failed: {e}"));

        assert_eq!(report2.converted_html_count, 0, "{fw_id}: resume should not reconvert html");
        assert_eq!(report2.converted_jsx_count, 0, "{fw_id}: resume should not reconvert jsx");
        assert_eq!(
            report2.already_done, 2,
            "{fw_id}: expected 2 done modules skipped on resume"
        );
    }

    let _ = fs::remove_dir_all(&base);
}
