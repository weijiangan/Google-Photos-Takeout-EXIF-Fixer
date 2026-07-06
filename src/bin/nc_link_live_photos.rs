// ===========================================================================
// nc-link-live-photos
//
// Reads the live-photo JSON produced by `gphotos-takeout-tool --live-photo-json`
// and wires up `files-live-photo` metadata on a Nextcloud server via WebDAV
// (Option A from NEXTCLOUD_LIVE_PHOTO_METADATA.md).
//
// Paths in the JSON are relative to the original --input directory.  The same
// relative structure is used on the server:
//   {nextcloud_url}/remote.php/dav/files/{user}/{remote_path}/{rel_path}
//
// Flow: PROPFIND (get file IDs) → PROPPATCH (cross-link)
// With --upload: ensure dirs → PUT files → PROPFIND → PROPPATCH
// ===========================================================================

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::Parser;
use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::blocking::Client;
use reqwest::Method;
use tracing::info;
use url::Url;

use gphotos_takeout_tool::live_photo::read_live_photo_json;

// ---------------------------------------------------------------------------
// CLI arguments
// ---------------------------------------------------------------------------

/// Link Live Photo pairs on Nextcloud via WebDAV PROPPATCH.
///
/// Paths in the JSON are relative (from the original --input directory).
/// They are used directly as the remote path under --remote-path.
#[derive(Parser, Debug)]
#[command(name = "nc-link-live-photos", version, about)]
struct Args {
    /// Path to live_photos.json produced by `gphotos-takeout-tool --live-photo-json`
    #[arg(long)]
    live_photo_json: PathBuf,

    /// Base URL of the Nextcloud instance (e.g. https://nextcloud.example.com)
    #[arg(long)]
    nextcloud_url: String,

    /// Nextcloud username
    #[arg(long)]
    username: String,

    /// Nextcloud password or app-password (prefer an app password)
    #[arg(long)]
    password: String,

    /// Remote directory under the user's files (e.g. "Photos").
    /// The relative path from the JSON is appended to this.
    #[arg(long, default_value = "Photos")]
    remote_path: String,

    /// Upload files to Nextcloud before linking.
    /// Requires --input-dir to locate the files on disk.
    #[arg(long, default_value_t = false)]
    upload: bool,

    /// The original --input directory passed to gphotos-takeout-tool.
    /// Only needed with --upload: we join this with the JSON relative
    /// paths to find the files on disk.
    #[arg(long, required_if_eq("upload", "true"))]
    input_dir: Option<PathBuf>,

    /// Show what would be done without making any changes
    #[arg(long, default_value_t = false)]
    dry_run: bool,

    /// Log level (debug, info, warn, error)
    #[arg(long, default_value = "info")]
    log: String,
}

// ---------------------------------------------------------------------------
// XML body builders
// ---------------------------------------------------------------------------

/// XML body for PROPFIND — requests `oc:fileid`.
fn propfind_body() -> &'static str {
    r#"<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:prop>
    <oc:fileid/>
  </d:prop>
</d:propfind>"#
}

/// XML body for PROPPATCH — sets `nc:metadata-files-live-photo` on a file.
fn proppatch_body(peer_file_id: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<d:propertyupdate xmlns:d="DAV:" xmlns:nc="http://nextcloud.org/ns">
  <d:set>
    <d:prop>
      <nc:metadata-files-live-photo>{}</nc:metadata-files-live-photo>
    </d:prop>
  </d:set>
</d:propertyupdate>"#,
        peer_file_id
    )
}

// ---------------------------------------------------------------------------
// WebDAV helpers
// ---------------------------------------------------------------------------

/// Build a WebDAV URL:
///   {base}/remote.php/dav/files/{user}/{remote_path}/{rel_path}
fn dav_url(base: &str, user: &str, remote_path: &str, rel_path: &str) -> Result<String> {
    let parsed =
        Url::parse(base).with_context(|| format!("Invalid --nextcloud-url: {base}"))?;
    let joined = parsed.join(&format!(
        "remote.php/dav/files/{user}/{remote_path}/{rel_path}"
    ))?;
    Ok(joined.to_string())
}

fn method_propfind() -> Method {
    Method::from_bytes(b"PROPFIND").expect("PROPFIND is a valid HTTP method")
}

fn method_proppatch() -> Method {
    Method::from_bytes(b"PROPPATCH").expect("PROPPATCH is a valid HTTP method")
}

fn method_mkcol() -> Method {
    Method::from_bytes(b"MKCOL").expect("MKCOL is a valid HTTP method")
}

/// Create intermediate directories on the server via MKCOL.
/// Ignores 405 (already exists).
fn ensure_dirs(
    client: &Client,
    base: &str,
    user: &str,
    remote_path: &str,
    rel_path: &str,
    username: &str,
    password: &str,
) -> Result<()> {
    let rel = Path::new(rel_path);
    let mut cumulative = String::new();

    if let Some(parent) = rel.parent() {
        for component in parent.components() {
            if !cumulative.is_empty() {
                cumulative.push('/');
            }
            cumulative.push_str(component.as_os_str().to_str().unwrap_or(""));

            let dir_url = dav_url(base, user, remote_path, &cumulative)?;
            let resp = client
                .request(method_mkcol(), &dir_url)
                .basic_auth(username, Some(password))
                .send()
                .with_context(|| format!("MKCOL failed for {dir_url}"))?;

            let status = resp.status();
            if status.is_success() {
                info!("  Created directory: {cumulative}");
            } else if status.as_u16() == 405 {
                // Already exists — fine.
            } else {
                let text = resp.text().unwrap_or_default();
                bail!("MKCOL returned {status} for {dir_url}: {text}");
            }
        }
    }
    Ok(())
}

/// Upload a file via WebDAV PUT.
fn upload_file(
    client: &Client,
    url: &str,
    username: &str,
    password: &str,
    local_path: &Path,
) -> Result<()> {
    let data = std::fs::read(local_path)
        .with_context(|| format!("Failed to read {}", local_path.display()))?;

    let resp = client
        .put(url)
        .basic_auth(username, Some(password))
        .body(data)
        .send()
        .with_context(|| format!("PUT failed for {url}"))?;

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().unwrap_or_default();
        bail!("PUT returned {status} for {url}: {text}");
    }
    Ok(())
}

/// PROPFIND — get the `oc:fileid` for a file.
fn get_file_id(client: &Client, url: &str, username: &str, password: &str) -> Result<String> {
    let body = propfind_body();
    let resp = client
        .request(method_propfind(), url)
        .basic_auth(username, Some(password))
        .header("Content-Type", "application/xml")
        .body(body)
        .send()
        .with_context(|| format!("PROPFIND failed for {url}"))?;

    let status = resp.status();
    let text = resp.text().unwrap_or_default();

    if !status.is_success() {
        bail!("PROPFIND returned {status} for {url}: {text}");
    }

    let mut reader = Reader::from_str(&text);
    let mut buf = Vec::new();
    let mut in_fileid = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e) | Event::Empty(ref e)) => {
                if e.name().as_ref() == b"{http://owncloud.org/ns}fileid" {
                    in_fileid = true;
                }
            }
            Ok(Event::Text(e)) => {
                if in_fileid {
                    let id = e
                        .unescape()
                        .context("Invalid XML text in oc:fileid")?
                        .to_string();
                    return Ok(id);
                }
            }
            Ok(Event::End(_)) => in_fileid = false,
            Ok(Event::Eof) => break,
            Err(e) => bail!("XML parse error in PROPFIND response: {e}"),
            _ => {}
        }
        buf.clear();
    }

    bail!("<oc:fileid> not found in PROPFIND response for {url}")
}

/// PROPPATCH — set `files-live-photo` on a file to point to its peer.
fn set_live_photo(
    client: &Client,
    url: &str,
    username: &str,
    password: &str,
    peer_file_id: &str,
) -> Result<()> {
    let body = proppatch_body(peer_file_id);
    let resp = client
        .request(method_proppatch(), url)
        .basic_auth(username, Some(password))
        .header("Content-Type", "application/xml")
        .body(body)
        .send()
        .with_context(|| format!("PROPPATCH failed for {url}"))?;

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().unwrap_or_default();
        bail!("PROPPATCH returned {status} for {url}: {text}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

fn main() -> Result<()> {
    let args = Args::parse();

    // Initialise tracing.
    if args.log != "off" {
        let filter = tracing_subscriber::EnvFilter::new(&args.log);
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    // Read the live-photo JSON.
    let export = read_live_photo_json(&args.live_photo_json).with_context(|| {
        format!(
            "Failed to read live-photo JSON: {}",
            args.live_photo_json.display()
        )
    })?;

    let pairs = &export.live_photos;

    if pairs.is_empty() {
        info!("No live photo pairs found in JSON file.");
        return Ok(());
    }

    info!(
        "Loaded {} live photo pair(s) from {}",
        pairs.len(),
        args.live_photo_json.display(),
    );
    info!("  remote:  {}/...", args.remote_path);

    // ---- dry-run ----
    if args.dry_run {
        info!("DRY RUN mode — no changes will be made.\n");
        for (i, pair) in pairs.iter().enumerate() {
            let sr = &pair.still;
            let vr = &pair.video;

            println!("[{}/{}] {}  <->  {}", i + 1, pairs.len(), sr, vr);

            if args.upload {
                println!("  Would ensure directories exist");
                println!("  Would upload {sr}");
                println!("  Would upload {vr}");
            }

            let still_url = dav_url(
                &args.nextcloud_url,
                &args.username,
                &args.remote_path,
                sr,
            );
            let video_url = dav_url(
                &args.nextcloud_url,
                &args.username,
                &args.remote_path,
                vr,
            );
            match (still_url, video_url) {
                (Ok(su), Ok(vu)) => {
                    println!("  Would PROPFIND: {su}");
                    println!("  Would PROPFIND: {vu}");
                    println!("  Would PROPPATCH {sr} → (video's file ID)");
                    println!("  Would PROPPATCH {vr} → (still's file ID)");
                }
                _ => {
                    println!("  ⚠  Could not construct WebDAV URLs");
                }
            }
            println!();
        }
        info!("Dry-run complete — no files were modified.");
        return Ok(());
    }

    // ---- real run ----
    let client = Client::builder()
        .user_agent("gphotos-takeout-tool/nc-link-live-photos")
        .build()
        .context("Failed to create HTTP client")?;

    let input_dir = args.input_dir.as_deref();

    let mut linked: u32 = 0;
    let mut failed: u32 = 0;
    let total = pairs.len();

    for (i, pair) in pairs.iter().enumerate() {
        let sr = &pair.still;
        let vr = &pair.video;

        println!("[{}/{}] {sr}  <->  {vr}", i + 1, total);

        let process = || -> Result<()> {
            let still_url = dav_url(
                &args.nextcloud_url,
                &args.username,
                &args.remote_path,
                sr,
            )?;
            let video_url = dav_url(
                &args.nextcloud_url,
                &args.username,
                &args.remote_path,
                vr,
            )?;

            // -- upload --
            if args.upload {
                let id = input_dir.context("--input-dir is required with --upload")?;

                ensure_dirs(
                    &client,
                    &args.nextcloud_url,
                    &args.username,
                    &args.remote_path,
                    sr,
                    &args.username,
                    &args.password,
                )?;
                ensure_dirs(
                    &client,
                    &args.nextcloud_url,
                    &args.username,
                    &args.remote_path,
                    vr,
                    &args.username,
                    &args.password,
                )?;

                let still_local = id.join(sr);
                let video_local = id.join(vr);

                info!("  Uploading {sr} ...");
                upload_file(
                    &client,
                    &still_url,
                    &args.username,
                    &args.password,
                    &still_local,
                )?;
                info!("  Uploading {vr} ...");
                upload_file(
                    &client,
                    &video_url,
                    &args.username,
                    &args.password,
                    &video_local,
                )?;
            }

            // -- get file IDs --
            info!("  Getting file ID for {sr} ...");
            let still_id =
                get_file_id(&client, &still_url, &args.username, &args.password)?;

            info!("  Getting file ID for {vr} ...");
            let video_id =
                get_file_id(&client, &video_url, &args.username, &args.password)?;

            println!("  IDs: {sr}={still_id}, {vr}={video_id}");

            // -- cross-link --
            info!("  Setting files-live-photo on {sr} → {video_id}");
            set_live_photo(
                &client,
                &still_url,
                &args.username,
                &args.password,
                &video_id,
            )?;

            info!("  Setting files-live-photo on {vr} → {still_id}");
            set_live_photo(
                &client,
                &video_url,
                &args.username,
                &args.password,
                &still_id,
            )?;

            Ok(())
        };

        match process() {
            Ok(()) => {
                println!("  ✓ Linked\n");
                linked += 1;
            }
            Err(e) => {
                eprintln!("  ✗ Error: {e:#}\n");
                failed += 1;
            }
        }
    }

    // ---- summary ----
    println!("══════════════════════════════════════════════");
    println!(
        "  {linked} pair(s) linked, {failed} failed  ({} total)",
        total
    );
    if failed > 0 {
        println!("  Run with --log debug for more details.");
    }
    println!("══════════════════════════════════════════════");

    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}
