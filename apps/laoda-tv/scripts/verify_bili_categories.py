#!/usr/bin/env python3
"""Live anonymous contracts for the four native PGC tabs. No TV input or saved credentials."""
import concurrent.futures
import datetime
import json
from pathlib import Path
from verify_bili_api import get


def check_category(season_type, keyword, cookie):
    params = dict(season_type=season_type, st=season_type, type=1, pagesize=6, order=2, sort=0)
    rank = get("pgc/season/rank/web/list", season_type=season_type, day=3)["list"]
    conditions = get("pgc/season/index/condition", season_type=season_type, type=1)
    first = get("pgc/season/index/result", page=1, **params)
    second = get("pgc/season/index/result", page=2, **params)
    style = next(f for f in conditions["filter"] if f["field"] == "style_id")
    option = next(v["keyword"] for v in style["values"] if v["keyword"] != "-1")
    filtered = get("pgc/season/index/result", page=1, style_id=option, **params)
    detail = get("pgc/view/web/season", season_id=rank[0]["season_id"])
    search = get("x/web-interface/search/type", cookie=cookie, search_type="media_ft", keyword=keyword, page=1)
    return {
        "rank_has_real_seasons": bool(rank) and all(i.get("season_id", 0) > 0 for i in rank),
        "server_filters_and_sort_available": bool(conditions["filter"]) and bool(conditions["order"]),
        "catalog_matches_category": bool(first["list"]) and all(i.get("season_type") == season_type for i in first["list"]),
        "pagination_has_distinct_seasons": bool(second["list"]) and {i["season_id"] for i in first["list"]}.isdisjoint(i["season_id"] for i in second["list"]),
        "category_filter_returns_content": bool(filtered["list"]) and all(i.get("season_type") == season_type for i in filtered["list"]),
        "details_have_episode_ids": bool(detail["episodes"]) and all(i.get("id", 0) > 0 for i in detail["episodes"]),
        "search_exposes_selected_category": any(i.get("season_type", i.get("media_type")) == season_type for i in search.get("result", [])),
    }


def main():
    visitor = get("x/frontend/finger/spi")
    cookie = "buvid3=" + visitor["b_3"] + "; buvid4=" + visitor["b_4"]
    categories = {"movies": (2, "创：战纪"), "series": (5, "西游记"),
                  "documentaries": (3, "守护解放西"), "variety": (7, "说唱新世代")}
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        futures = {name: pool.submit(check_category, *args, cookie) for name, args in categories.items()}
        checks = {name: future.result() for name, future in futures.items()}
    all_checks = [passed for group in checks.values() for passed in group.values()]
    report = {"time": datetime.datetime.now(datetime.timezone.utc).isoformat(), "anonymous_only": True,
              "tv_interaction": False, "checks": checks, "passed": sum(all_checks), "total": len(all_checks),
              "authenticated_playback": "existing shared PGC resolver; user manual validation pending"}
    target = Path(__file__).resolve().parents[1] / "docs/validation/bilibili-categories-api.json"
    target.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(report, ensure_ascii=False))
    assert all(all_checks), "A PGC category contract failed"


if __name__ == "__main__":
    main()
