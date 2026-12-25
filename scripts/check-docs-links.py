#!/usr/bin/env python3
"""Check the links inside a built Hugo site: every page, file and #anchor they point to.

Hugo and the hugo-book theme check that a linked page exists (BookPortableLinks), but
never that its #anchor does. This reads every HTML file of the built site, collects the
ids each page defines, and reports every internal reference whose target is missing:
<a href> links, <link href> resources (stylesheet, manifest, icons, canonical), SVG
<use href> / <use xlink:href> icons (the fragment must be an id of that SVG file, or of
the page itself for a bare #id), and the destination of an alias page's
<meta http-equiv="refresh">.

With --published-urls it also compares the site with a list of every page URL ever published.
A listed URL the site no longer has is an error, so a page cannot be moved or removed without
an alias. A page missing from the list is one too, so the list stays complete.

Usage:
  scripts/check-docs-links.py docs/public --hugo-config docs/hugo.toml \
      --published-urls docs/published-urls.txt
  scripts/check-docs-links.py docs/public --base-url https://doug.sh/docs/m0601-rs/
Exit status: 0 when every internal reference resolves and the list matches, 1 otherwise.
"""

import argparse
import re
import sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urljoin, urlsplit

# A meta refresh's content is "<seconds>; url=<destination>", the url part optionally quoted.
_REFRESH_DESTINATION = re.compile(r"""^\s*\d*\s*[;,]\s*url\s*=\s*['"]?([^'"]+?)['"]?\s*$""", re.IGNORECASE)


class _PageScanner(HTMLParser):
    """Collects the ids a page (or SVG file) defines and the targets it references."""

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.defined_ids = set()
        # (target, kind): kind is "use" for an SVG <use> reference, "link" for everything else.
        self.references = []

    def handle_starttag(self, tag, attrs):
        attribute_values = dict(attrs)
        if attribute_values.get("id"):
            self.defined_ids.add(attribute_values["id"])
        if tag == "a" and attribute_values.get("name"):
            self.defined_ids.add(attribute_values["name"])
        if tag in ("a", "link") and attribute_values.get("href"):
            self.references.append((attribute_values["href"], "link"))
        if tag == "use":
            use_target = attribute_values.get("href") or attribute_values.get("xlink:href")
            if use_target:
                self.references.append((use_target, "use"))
        if tag == "meta" and (attribute_values.get("http-equiv") or "").lower() == "refresh":
            refresh_match = _REFRESH_DESTINATION.match(attribute_values.get("content") or "")
            if refresh_match:
                self.references.append((refresh_match.group(1), "link"))

    # Self-closing tags (<use .../>, minified SVG) carry references too.
    handle_startendtag = handle_starttag


def _scan_file(file_path):
    scanner = _PageScanner()
    scanner.feed(file_path.read_text(encoding="utf-8", errors="replace"))
    return scanner


def _with_trailing_slash(url):
    # urljoin drops the last path segment of a base without one, so
    # https://host/docs/site would resolve page links against https://host/docs/.
    return url if url.endswith("/") else url + "/"


def _page_url(site_root, html_path, base_url):
    relative_path = html_path.relative_to(site_root).as_posix()
    # Only a file named exactly index.html is served at its directory's URL (not searchindex.html).
    if relative_path == "index.html" or relative_path.endswith("/index.html"):
        relative_path = relative_path[: -len("index.html")]
    return urljoin(base_url, relative_path)


def _file_for_url_path(site_root, base_path, url_path):
    """The file of the built site that serves url_path, or None if url_path is outside it."""
    if not url_path.startswith(base_path):
        return None
    site_relative_path = unquote(url_path[len(base_path):])
    candidate = site_root / site_relative_path
    if site_relative_path == "" or site_relative_path.endswith("/"):
        return candidate / "index.html"
    if candidate.is_dir():
        return candidate / "index.html"
    return candidate


def _fragment_is_defined(fragment, target_file, scanned_files, reference_kind):
    target_scan = scanned_files.get(target_file.resolve())
    if target_scan is None:
        return False
    if fragment in target_scan.defined_ids:
        return True
    # Browsers scroll an HTML page to its top for #top (any case) even without such an id. An
    # SVG <use> has no such implicit target: it needs a real id.
    return reference_kind == "link" and target_file.suffix == ".html" and fragment.lower() == "top"


def find_broken_links(site_root, base_url):
    """Every internal reference of the site whose target file or anchor does not exist.

    Returns a list of (page, href, problem) tuples, page relative to site_root.
    """
    site_root = Path(site_root)
    base_url = _with_trailing_slash(base_url)
    base_parts = urlsplit(base_url)
    base_path = base_parts.path
    html_files = sorted(site_root.rglob("*.html"))
    svg_files = sorted(site_root.rglob("*.svg"))
    scanned_files = {file_path.resolve(): _scan_file(file_path) for file_path in html_files + svg_files}
    broken_links = []
    for html_path in html_files:
        page_url = _page_url(site_root, html_path, base_url)
        page_name = html_path.relative_to(site_root).as_posix()
        for href, reference_kind in scanned_files[html_path.resolve()].references:
            absolute_url = urlsplit(urljoin(page_url, href))
            if absolute_url.scheme not in ("http", "https"):
                continue
            if (absolute_url.scheme, absolute_url.netloc) != (base_parts.scheme, base_parts.netloc):
                continue
            target_file = _file_for_url_path(site_root, base_path, absolute_url.path)
            if target_file is None:
                continue
            if not target_file.is_file():
                problem = "no such page" if target_file.suffix == ".html" else "no such file"
                broken_links.append((page_name, href, problem))
                continue
            fragment = unquote(absolute_url.fragment)
            if not fragment or target_file.suffix not in (".html", ".svg"):
                continue
            if not _fragment_is_defined(fragment, target_file, scanned_files, reference_kind):
                broken_links.append((page_name, href, f"no anchor #{fragment}"))
    return broken_links


def read_published_urls(list_path):
    """The site-relative page URLs in the list, such as /guides/faq/. Blank lines and # comments are skipped."""
    published_urls = []
    for list_line in Path(list_path).read_text(encoding="utf-8").splitlines():
        published_url = list_line.strip()
        if not published_url or published_url.startswith("#"):
            continue
        if not (published_url.startswith("/") and published_url.endswith("/")):
            raise ValueError(f"{list_path}: {published_url!r} must start and end with a slash")
        published_urls.append(published_url)
    return published_urls


def compare_published_urls(site_root, published_urls):
    """(gone, unlisted): listed URLs the site has no page for, and its pages the list lacks.

    An alias page counts as a page: it keeps the old URL working.
    """
    site_root = Path(site_root)
    built_urls = set()
    for index_path in site_root.rglob("index.html"):
        page_directory = index_path.parent.relative_to(site_root).as_posix()
        built_urls.add("/" if page_directory == "." else f"/{page_directory}/")
    return sorted(set(published_urls) - built_urls), sorted(built_urls - set(published_urls))


def base_url_from_hugo_config(config_path):
    """The baseURL of a Hugo TOML config file, so the check follows the site's own setting."""
    try:
        import tomllib  # Python 3.11+
    except ModuleNotFoundError:
        return _base_url_from_toml_text(Path(config_path).read_text(encoding="utf-8"), config_path)

    with open(config_path, "rb") as config_file:
        hugo_config = tomllib.load(config_file)
    # Hugo's config keys are case-insensitive (baseURL, baseurl).
    for config_key, config_value in hugo_config.items():
        if config_key.lower() == "baseurl" and isinstance(config_value, str) and config_value:
            return config_value
    raise ValueError(f"{config_path} sets no baseURL")


# A top-level baseURL line: key in any case, a quoted value, an optional comment after it.
_BASE_URL_LINE = re.compile(r"""^\s*baseurl\s*=\s*(?:"([^"]*)"|'([^']*)')\s*(?:#.*)?$""", re.IGNORECASE)


def _base_url_from_toml_text(config_text, config_path):
    """baseURL without tomllib (Python 3.10): the first top-level baseURL line, before any table."""
    for config_line in config_text.splitlines():
        if config_line.lstrip().startswith("["):
            break
        base_url_match = _BASE_URL_LINE.match(config_line)
        if base_url_match:
            config_value = base_url_match.group(1) if base_url_match.group(1) is not None else base_url_match.group(2)
            if config_value:
                return config_value
    raise ValueError(f"{config_path} sets no baseURL")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Check that every internal link, resource and anchor of a built Hugo site resolves."
    )
    parser.add_argument("site_root", help="the built site, e.g. docs/public")
    base_url_source = parser.add_mutually_exclusive_group(required=True)
    base_url_source.add_argument(
        "--hugo-config", help="the Hugo TOML config to read baseURL from, e.g. docs/hugo.toml"
    )
    base_url_source.add_argument(
        "--base-url", help="the site's baseURL, e.g. https://doug.sh/docs/m0601-rs/"
    )
    parser.add_argument(
        "--published-urls", help="the list of every page URL ever published, e.g. docs/published-urls.txt"
    )
    arguments = parser.parse_args(argv)
    site_root = Path(arguments.site_root)
    if not (site_root / "index.html").is_file():
        print(f"ERROR: {site_root} has no index.html; build the site first.", file=sys.stderr)
        return 1
    if arguments.hugo_config:
        try:
            base_url = base_url_from_hugo_config(arguments.hugo_config)
        except (OSError, ValueError) as config_error:
            print(f"ERROR: {config_error}", file=sys.stderr)
            return 1
    else:
        base_url = arguments.base_url
    gone_urls, unlisted_urls = [], []
    if arguments.published_urls:
        try:
            published_urls = read_published_urls(arguments.published_urls)
        except (OSError, ValueError) as list_error:
            print(f"ERROR: {list_error}", file=sys.stderr)
            return 1
        gone_urls, unlisted_urls = compare_published_urls(site_root, published_urls)
    for gone_url in gone_urls:
        print(f"{gone_url}: published before, now missing: add it to `aliases:` of the page that replaces it")
    for unlisted_url in unlisted_urls:
        print(f"{unlisted_url}: new page: add this URL to {arguments.published_urls}")
    broken_links = find_broken_links(site_root, base_url)
    for page_name, href, problem in broken_links:
        print(f"{page_name}: {href}: {problem}")
    if broken_links:
        print(f"{len(broken_links)} broken internal link(s).", file=sys.stderr)
    if gone_urls or unlisted_urls:
        print(f"{len(gone_urls)} published URL(s) missing, {len(unlisted_urls)} not listed.", file=sys.stderr)
    if broken_links or gone_urls or unlisted_urls:
        return 1
    print("Every internal link, resource and anchor resolves.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
