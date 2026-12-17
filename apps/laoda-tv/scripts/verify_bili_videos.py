#!/usr/bin/env python3
"""Anonymous archive playback contracts. URLs stay in memory; no TV interaction or account reads."""
import datetime
import json
from pathlib import Path
import urllib.request
from verify_bili_api import get, HEADERS


def archive(item):
    return item.get("aid", 0) > 0 and item.get("cid", 0) > 0 and not item.get("is_ogv") and not item.get("season_type", 0)


def range_read(url, offset):
    url = url.replace("http://", "https://", 1)
    headers = dict(HEADERS, Range=f"bytes={offset}-{offset + 1023}")
    with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=20) as response:
        data = response.read(1024)
        return response.status == 206 and len(data) == 1024 and response.headers.get("Content-Range", "").startswith(f"bytes {offset}-")


def main():
    first = get("x/web-interface/popular", ps=20, pn=1)
    second = get("x/web-interface/popular", ps=20, pn=2)
    items = [item for item in first["list"] if archive(item)]
    following = [item for item in second["list"] if archive(item)]
    checks = {
        "feed_has_ordinary_archive_ids": bool(items),
        "second_page_has_new_videos": bool({i["aid"] for i in following} - {i["aid"] for i in items}),
    }
    for index, item in enumerate(items[:3]):
        data = get("x/player/playurl", avid=item["aid"], cid=item["cid"], qn=80, fnval=4048, fnver=0, fourk=1)
        dash = data.get("dash", {})
        videos = [v for v in dash.get("video", []) if v["id"] <= 80 and v.get("codecs", "").startswith("avc")]
        audios = [a for a in dash.get("audio", []) if a.get("codecs", "").startswith("mp4a")]
        checks[f"video_{index + 1}_has_tv_avc_aac_dash"] = bool(videos) and bool(audios) and dash.get("duration", 0) > 0
        if index == 0 and videos and audios:
            video = max(videos, key=lambda v: v["id"])
            audio = max(audios, key=lambda a: a.get("bandwidth", 0))
            checks["video_segment_index_available"] = bool(video.get("segment_base", video.get("SegmentBase")))
            checks["cdn_video_head_range"] = range_read(video.get("base_url", video.get("baseUrl")), 0)
            checks["cdn_video_seek_range"] = range_read(video.get("base_url", video.get("baseUrl")), 262144)
            checks["cdn_audio_range"] = range_read(audio.get("base_url", audio.get("baseUrl")), 0)
    report = {"time": datetime.datetime.now(datetime.timezone.utc).isoformat(), "anonymous_only": True,
              "tv_interaction": False, "checks": checks, "passed": sum(checks.values()), "total": len(checks),
              "signed_urls_saved": False, "authenticated_playback": "pending user manual verification"}
    target = Path(__file__).resolve().parents[1] / "docs/validation/bilibili-videos-api.json"
    target.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(report, ensure_ascii=False))
    assert all(checks.values()), "An ordinary-video API contract failed"


if __name__ == "__main__":
    main()
