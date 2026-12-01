# Cloud Run deployment runbook

Docker and `gcloud` are not available on the development Mac, so deployment is
intentionally manual and approval-gated. Run these commands from the repository
root in an authenticated Cloud Shell or CI runner.

## Build and push

Set the project, region, Artifact Registry repository, and image explicitly:

```bash
gcloud config set project PROJECT_ID
gcloud services enable run.googleapis.com cloudbuild.googleapis.com artifactregistry.googleapis.com
gcloud builds submit \
  --config plugin/mcp/cloudbuild.yaml \
  --substitutions=_IMAGE=REGION-docker.pkg.dev/PROJECT_ID/REPOSITORY/gtfs-validator:0.1.0,_COMMIT_SHA=$(git rev-parse HEAD) \
  .
```

Run `git status --short` first and require no output. The build command embeds
the exact checked-out commit; do not build or deploy from a dirty worktree.

The Artifact Registry repository must already exist in `REGION`.

## Deploy

The following capacity candidate raises the ZIP cap to 100 MiB and memory to 4 GiB.
Validate with Linux/container benchmarks before production rollout; ZIP size alone
is not a memory guarantee. Keep minimum instances at zero for idle cost control. Concurrency is intentionally one because the native Analyzer can use
hundreds of MiB for a feed much smaller than its compressed ZIP.

```bash
gcloud run deploy gtfs-validator \
  --image REGION-docker.pkg.dev/PROJECT_ID/REPOSITORY/gtfs-validator:0.1.0 \
  --region REGION \
  --platform managed \
  --allow-unauthenticated \
  --memory 4Gi \
  --cpu 2 \
  --concurrency 1 \
  --min-instances 0 \
  --max-instances 2 \
  --timeout 120s \
  --set-env-vars GTFS_MAX_DOWNLOAD_BYTES=104857600,GTFS_TOTAL_TIMEOUT_SECONDS=105,GTFS_ANALYZER_TIMEOUT_SECONDS=90,GTFS_MAX_CONCURRENT_ANALYSES=1,GTFS_SUBJECT_RATE_LIMIT=12,GTFS_SUBJECT_RATE_WINDOW_SECONDS=60,GTFS_MAX_TRACKED_SUBJECTS=10000,GTFS_GLOBAL_RATE_LIMIT=60,GTFS_GLOBAL_RATE_WINDOW_SECONDS=60,MCP_ALLOWED_HOST=SERVICE_HOST,GTFS_ANALYZER_WEB_URL=https://ttezer.github.io/gtfs-analyzer/,OPENAI_APPS_CHALLENGE_TOKEN=CHALLENGE_TOKEN
```

Set `OPENAI_APPS_CHALLENGE_TOKEN` to the exact token shown by the OpenAI
Plugins dashboard during domain verification. Do not commit that token.

After deployment, obtain the service URL:

```bash
gcloud run services describe gtfs-validator --region REGION --format='value(status.url)'
```

The MCP endpoint is that URL with `/mcp` appended. Verify it with an MCP
initialize request and `tools/list` before putting it into a plugin connection.

Replace `SERVICE_HOST` with the hostname returned by Cloud Run, without the
scheme or `/mcp` path. Keep this value exact; it is also the Host-header allowlist.

Do not put a signed ChatGPT download URL, API key, or other credential in the
image, manifest, or committed files.
