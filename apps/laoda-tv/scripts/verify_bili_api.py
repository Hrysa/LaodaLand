#!/usr/bin/env python3
"""Anonymous API contract checks only. Never drives the TV or reads a saved account."""
import concurrent.futures
import datetime
import json
from pathlib import Path
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
HEADERS = {
    "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Referer": "https://www.bilibili.com/",
}


def get(path, cookie="", **params):
    url = "https://api.bilibili.com/" + path + "?" + urllib.parse.urlencode(params)
    headers = dict(HEADERS)
    if cookie:
        headers["Cookie"] = cookie
    with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=25) as response:
        root = json.loads(response.read(4 * 1024 * 1024))
    assert root.get("code") == 0, f"API response code {root.get('code')}"
    return root.get("data", root.get("result", {}))


def main():
    visitor = get("x/frontend/finger/spi")
    cookie = "buvid3=" + visitor["b_3"] + "; buvid4=" + visitor["b_4"]
    params = dict(season_type=2, st=2, type=1, pagesize=6, order=2, sort=0)
    calls = {
        "rank": lambda: get("pgc/season/rank/web/list", season_type=2, day=3),
        "filters": lambda: get("pgc/season/index/condition", season_type=2, type=1),
        "page1": lambda: get("pgc/season/index/result", page=1, **params),
        "page2": lambda: get("pgc/season/index/result", page=2, **params),
        "filtered": lambda: get("pgc/season/index/result", page=1, style_id=10023, area=3, **params),
        "search": lambda: get("x/web-interface/search/type", cookie=cookie, search_type="media_ft", keyword="创：战纪", page=1),
        "detail": lambda: get("pgc/view/web/season", season_id=12548),
        "play": lambda: get("pgc/player/web/playurl", ep_id=199612, qn=80, fnval=4048, fnver=0, fourk=1, from_client="BROWSER", drm_tech_type=2),
    }
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        futures = {key: pool.submit(call) for key, call in calls.items()}
        results = {key: future.result() for key, future in futures.items()}
    fields = [entry["field"] for entry in results["filters"]["filter"]]
    first = {entry["season_id"] for entry in results["page1"]["list"]}
    second = {entry["season_id"] for entry in results["page2"]["list"]}
    checks = {
        "hot_rank_has_real_season_ids": all(item.get("season_id", 0) > 0 for item in results["rank"]["list"]) and bool(results["rank"]["list"]),
        "provider_filter_fields_available": all(field in fields for field in ["area", "style_id", "release_date", "season_status"]),
        "provider_sort_options_available": bool(results["filters"]["order"]),
        "catalog_has_total_and_next_page": results["page1"]["total"] > 0 and bool(results["page1"]["has_next"]),
        "pagination_has_distinct_movies": bool(first) and bool(second) and first.isdisjoint(second),
        "combined_filters_return_movies": bool(results["filtered"]["list"]),
        "search_returns_matching_movie": any(item.get("season_type") == 2 and item.get("season_id") == 48774 for item in results["search"].get("result", [])),
        "detail_has_playable_episode_ids": all(item.get("id", 0) > 0 for item in results["detail"]["episodes"]) and bool(results["detail"]["episodes"]),
        "anonymous_preview_is_explicit": results["play"].get("is_preview") == 1 and bool(results["play"].get("durl") or results["play"].get("dash")),
    }
    report = {
        "time": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "anonymous_only": True,
        "tv_interaction": False,
        "checks": checks,
        "passed": sum(checks.values()),
        "total": len(checks),
        "authenticated_login_and_playback": "pending user manual validation",
    }
    target = ROOT / "docs/validation/bilibili-api.json"
    target.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(report, ensure_ascii=False))
    assert all(checks.values()), "A Bilibili API contract check failed"


if __name__ == "__main__":
    main()
