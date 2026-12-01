"""Wait for the GitHub Actions run of a commit, then print each job's result.

Usage: python3 tools/dev/ci-wait.py [COMMIT]   (default: HEAD)

Reads only the public API (no sign-in needed). A failed test's panic lines
come back as annotations, printed under the job.
"""
import json
import subprocess
import sys
import time
import urllib.request

REPO = "HorusExE69/feather"
API = f"https://api.github.com/repos/{REPO}"
sha = sys.argv[1] if len(sys.argv) > 1 else subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "feather-ci-wait", "Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(req, timeout=20) as r:
        return json.load(r)


deadline = time.time() + 90 * 60
run = None
while time.time() < deadline:
    try:
        runs = get(f"{API}/actions/runs?head_sha={sha}")["workflow_runs"]
        run = runs[0] if runs else None
        if run and run["status"] == "completed":
            break
    except Exception as e:  # network hiccup or rate limit: try again later
        print(f"(retry: {e})", file=sys.stderr)
    time.sleep(90)

if not run:
    sys.exit(f"no run found for {sha}")
print(f"run {run['id']}: {run['status']} / {run['conclusion']}  {run['html_url']}")
for job in get(run["jobs_url"])["jobs"]:
    print(f"  {job['name']}: {job['conclusion']}")
    if job["conclusion"] not in ("success", "skipped"):
        for a in get(f"{API}/check-runs/{job['id']}/annotations"):
            if "Node.js" not in a["message"]:
                print(f"      {a['message'][:300]}")
