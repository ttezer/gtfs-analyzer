#!/usr/bin/env python3
import argparse,collections,hashlib,json,os,re,shutil,subprocess,time,zipfile
from pathlib import Path

try:
    import ijson
except Exception:
    ijson=None

# Keep both validators under the same per-feed wall-clock budget so a slower
# analyzer run is not turned into a false corpus discrepancy.
# Was 420 s. In run 41518940787 the two 543 MB feeds (mdb-3215, mdb-784) hit it on
# the MobilityData side at ~425 s while the analyzer took 282-298 s, so the run had
# no complete timing for its heaviest feeds. 1800 s leaves room for both; the longest
# shard in that run took 807 s against a 300-minute job limit.
ANALYZER_TIMEOUT=1800
MD_TIMEOUT=1800
DOWNLOAD_TIMEOUT=300
# `mdb-2014` could not be downloaded in run-31934698855 because it was 1.2 GB
# (`download_status=failed`, both validators `not_run`), and a separate "residual" workflow
# was proposed for a single feed (#139). The correct fix was not a separate job, but a limit
# covering the largest feed in the real catalog: 2.5 GB, the same value used in #139's isolated
# job. The limit was NOT REMOVED—unbounded downloads consume runner disk and leave the feed
# "hung" rather than "failed".
MAX_DOWNLOAD=2_500_000_000
# The day both validators judge every feed by. It is fixed so that runs compare, but a stale day
# raises no error: calendars that began since then look like future ones.
BENCH_DATE="20261230"
MD_DATE=f"{BENCH_DATE[:4]}-{BENCH_DATE[4:6]}-{BENCH_DATE[6:]}"
ANALYZER_PROFILES=("auto","v3","v4")

def slurp(p,limit=6000):
    p=Path(p)
    if not p.exists(): return ""
    s=p.read_text(errors="replace")
    return s[:limit]

def timing(p):
    p=Path(p)
    if not p.exists(): return {}
    s=p.read_text(errors="replace")
    def g(pat):
        m=re.search(pat,s,re.M)
        return m.group(1).strip() if m else None
    return {
      # ⚠️ The pattern is anchored to the CLOSING PARENTHESIS, NOT `.*?:`. `/usr/bin/time -v` prints:
      #     Elapsed (wall clock) time (h:mm:ss or m:ss): 0:01.23
      # The lazy `.*?:` searches for the FIRST colon after "time"; that colon is in the
      # LABEL, not the value (`(h:mm:ss`), so the captured group became `mm:ss or m:ss): 0:01.23`.
      # `elapsed_seconds()` split it into five parts and silently returned None—the time column
      # was therefore EMPTY in all 4,259 rows of run-31934698855 (#149).
      # `max_rss_kb` was unaffected because its pattern is unambiguous; having half the
      # measurement work concealed the defect.
      "elapsed":g(r"Elapsed \(wall clock\) time[^)]*\):\s*(.+)$"),
      "user_s":g(r"User time \(seconds\):\s*(.+)$"),
      "system_s":g(r"System time \(seconds\):\s*(.+)$"),
      "max_rss_kb":int(g(r"Maximum resident set size \(kbytes\):\s*(\d+)") or 0),
      "cpu":g(r"Percent of CPU this job got:\s*(.+)$"),
    }

def parse_profiles(raw):
    """Return a stable, duplicate-free analyzer profile list.

    ``auto`` keeps the historical result contract; explicit ``v3`` and ``v4``
    runs are additional measurements over the same downloaded ZIP.
    """
    values=[x.strip().lower() for x in str(raw or "").split(",") if x.strip()]
    if not values:
        raise ValueError("at least one analyzer profile is required")
    unknown=sorted(set(values)-set(ANALYZER_PROFILES))
    if unknown:
        raise ValueError(
            f"unknown analyzer profile(s): {', '.join(unknown)}; "
            f"choose from {', '.join(ANALYZER_PROFILES)}"
        )
    return list(dict.fromkeys(values))

def run_timed(cmd,timefile,stdout,stderr,timeout_s,cwd=None):
    full=["/usr/bin/time","-v","-o",str(timefile),"timeout","--signal=TERM","--kill-after=10s",f"{timeout_s}s",*cmd]
    with open(stdout,"wb") as out, open(stderr,"wb") as err:
        p=subprocess.run(full,stdout=out,stderr=err,cwd=cwd)
    return p.returncode

def parse_download_metadata(raw):
    """Parse curl's machine-readable response trailer.

    A catalog URL can return a successful HTTP response whose body is an HTML
    or XML error page. Keeping the HTTP metadata beside the ZIP decision makes
    ``not_zip`` diagnosable instead of accidentally reading it as "not a feed".
    """
    fields=(raw or "").rstrip("\n").split("\t")
    if len(fields) != 4:
        return {"effective_url": (raw or "").strip() or None}
    effective,http_status,content_type,downloaded=fields
    try:
        http_status=int(http_status)
    except ValueError:
        http_status=None
    try:
        downloaded=int(downloaded)
    except ValueError:
        downloaded=None
    return {
        "effective_url": effective or None,
        "http_status": http_status,
        "content_type": content_type or None,
        "response_bytes": downloaded,
    }

def sha256_file(path):
    import hashlib
    digest=hashlib.sha256()
    with Path(path).open("rb") as fh:
        for chunk in iter(lambda:fh.read(8*1024*1024),b""):
            digest.update(chunk)
    return digest.hexdigest()

def download(url,dest,max_time=DOWNLOAD_TIMEOUT,max_size=MAX_DOWNLOAD):
    cmd=["curl","--fail","--location","--silent","--show-error",
         "--retry","2","--retry-delay","2","--retry-all-errors",
         "--connect-timeout","20","--max-time",str(max_time),
         "--max-filesize",str(max_size),url,"-o",str(dest)]
    cmd[1:1]=["--write-out","%{url_effective}\t%{http_code}\t%{content_type}\t%{size_download}\n"]
    p=subprocess.run(cmd,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    return (p.returncode,
            p.stderr.decode("utf-8","replace")[:3000],
            parse_download_metadata(p.stdout.decode("utf-8","replace")))

def small_notice(n):
    keep=("id","rule_id","severity","rule_class","entity_type","entity_id","scope_key",
          "file","line","field","observed_value","expected_value","details","message","remediation")
    return {k:n.get(k) for k in keep if n.get(k) not in (None,{},[])}

def partial_from_events(events):
    """The top-level `partial` object from an ijson event stream, or None. Stops at the first
    top-level key after it, or at `notices`, so a complete run is not read to the end."""
    builder=None
    for prefix,event,value in events:
        if prefix=="" and event=="map_key":
            if builder is not None or value=="notices":
                break
            if value=="partial":
                builder=_object_builder()
            continue
        if builder is not None:
            builder.event(event,value)
    return builder.value if builder is not None else None

def _object_builder():
    if ijson is not None:
        return ijson.ObjectBuilder()
    return _MiniBuilder()

class _MiniBuilder:
    """Minimal stand-in for ijson.ObjectBuilder (tests run without ijson)."""
    def __init__(self):
        self.value=None; self.stack=[]; self.key=None
    def _put(self,v):
        if not self.stack: self.value=v; return
        top=self.stack[-1]
        if isinstance(top,list): top.append(v)
        else: top[self.key]=v
    def event(self,event,value):
        if event=="map_key": self.key=value
        elif event in ("start_map","start_array"):
            v={} if event=="start_map" else []
            self._put(v); self.stack.append(v)
        elif event in ("end_map","end_array"): self.stack.pop()
        else: self._put(value)

def small_partial(partial):
    """The run's PartialReport, trimmed for the shard file (None when the run was complete)."""
    if not isinstance(partial,dict):
        return None
    keys=("root_structural_errors","unavailable_files","skipped_stages","skipped_checks")
    out={k:[str(x)[:300] for x in (partial.get(k) or [])[:50]] for k in keys}
    return out if any(out.values()) else None

def parse_analyzer(report):
    report=Path(report)
    out={"report_bytes":report.stat().st_size}
    by_rule=collections.Counter(); by_class=collections.Counter(); by_sev=collections.Counter()
    samples={}
    status=None; scores=None; partial=None
    if ijson is not None:
        try:
            with report.open("rb") as f:
                vals=ijson.items(f,"status")
                status=next(vals,None)
            # The R5 scorecard (`reports.r5`) is read in a separate pass; it does not share
            # the notice stream's prefix. Scores were already calculated during the run, but
            # no consumer stored them—the average score could not be measured across 11 runs.
            with report.open("rb") as f:
                r5=next(ijson.items(f,"reports.r5"),None)
            # ijson returns numbers as `Decimal`, and `Decimal` cannot be written to JSONL—
            # without conversion, writing the shard output raises TypeError.
            if r5: scores={k:float(v) for k,v in r5.items()}
            # `partial` (PartialReport): which limit or structural error stopped part of the run.
            # The engine omits the key on a complete run, so `ijson.items(f, "partial")` would scan
            # the whole report for nothing; read top-level events only, up to "notices".
            with report.open("rb") as f:
                partial=partial_from_events(ijson.parse(f))
            with report.open("rb") as f:
                for n in ijson.items(f,"notices.item"):
                    rid=n.get("rule_id") or "(none)"
                    by_rule[rid]+=1
                    by_class[n.get("rule_class") or "(none)"]+=1
                    by_sev[n.get("severity") or "(none)"]+=1
                    if rid not in samples:
                        samples[rid]=small_notice(n)
        except Exception as e:
            out["parse_error"]=repr(e)
    else:
        try:
            d=json.loads(report.read_text())
            status=d.get("status")
            scores=(d.get("reports") or {}).get("r5")
            partial=d.get("partial")
            for n in d.get("notices",[]):
                rid=n.get("rule_id") or "(none)"
                by_rule[rid]+=1
                by_class[n.get("rule_class") or "(none)"]+=1
                by_sev[n.get("severity") or "(none)"]+=1
                if rid not in samples:
                    samples[rid]=small_notice(n)
        except Exception as e:
            out["parse_error"]=repr(e)
    out.update({
      "status":status,
      "notice_count":sum(by_rule.values()),
      "by_rule":dict(by_rule),
      "by_class":dict(by_class),
      "by_severity":dict(by_sev),
      "samples":samples,
      "scores":scores,
      "partial":small_partial(partial),
    })
    return out

def parse_md_report(report):
    report=Path(report)
    d=json.loads(report.read_text())
    s=d.get("summary",{})
    groups=[]
    for x in d.get("notices",[]):
        groups.append({
          "code":x.get("code"),
          "severity":x.get("severity"),
          "totalNotices":x.get("totalNotices",0),
          "sampleNotices":(x.get("sampleNotices") or [])[:2],
        })
    return {
      "report_bytes":report.stat().st_size,
      "validator_version":s.get("validatorVersion"),
      "validation_time_seconds":s.get("validationTimeSeconds"),
      "max_memory_bytes":s.get("maxMemory"),
      "notice_groups":len(groups),
      "notice_total":sum(int(x.get("totalNotices") or 0) for x in groups),
      "groups":groups,
      "summary_counts":{k:v for k,v in s.items() if isinstance(v,(int,float,str,bool,type(None)))},
    }

def classify_analyzer(exit_code,report,stderr):
    low=stderr.lower()
    if report.exists():
        # A report on disk is not proof of a finished run: `timeout` SIGTERMs the
        # process (124) or the kernel kills it (137) after it has already written
        # part of its output. classify_md has always distinguished this; the
        # analyzer side silently reported truncated runs as clean until mdb-2014
        # was killed at 300 s and still counted as "completed" with 1.55M notices.
        if exit_code in (124,137): return "partial_timeout"
        return "completed"
    if exit_code in (124,137) or "timed out" in low:
        return "timeout"
    if "out of memory" in low or "cannot allocate memory" in low:
        return "oom"
    if "fatal" in low or "zip" in low or "csv" in low:
        return "fatal_or_input_error"
    return "no_report"

def classify_md(exit_code,report,sys_errors,stderr):
    low=stderr.lower()
    has_sys=bool(sys_errors and sys_errors.get("notices"))
    oom="outofmemoryerror" in low or "java heap space" in low or "out of memory" in low
    if report.exists():
        if oom: return "partial_oom"
        if has_sys: return "partial_internal"
        if exit_code in (124,137): return "partial_timeout"
        return "completed"
    if exit_code in (124,137) or "timed out" in low: return "timeout"
    if oom: return "oom"
    if has_sys: return "internal_error"
    return "no_report"

def run_analyzer_profile(analyzer,z,work,profile):
    profile_dir=work/"analyzer"/profile
    profile_dir.mkdir(parents=True,exist_ok=True)
    report=profile_dir/"report.json"
    cmd=[str(analyzer),"validate",str(z),"--json","--lang","en","--today",BENCH_DATE,"--output",str(report)]
    if profile!="auto":
        cmd += ["--gtfs-jp-profile",profile]
    exit_code=run_timed(
        cmd,profile_dir/"time.txt",profile_dir/"stdout.txt",profile_dir/"stderr.txt",ANALYZER_TIMEOUT)
    stderr=slurp(profile_dir/"stderr.txt")
    result={"profile":profile,"exit_code":exit_code,"timing":timing(profile_dir/"time.txt"),"stderr_head":stderr}
    if report.exists():
        try: result.update(parse_analyzer(report))
        except Exception as e: result["parse_error"]=repr(e)
    result["state"]=classify_analyzer(exit_code,report,stderr)
    return result

def host_info():
    """CPU and memory of the runner, so per-feed timings can be compared across shards."""
    info={"nproc":os.cpu_count()}
    try:
        for line in Path("/proc/cpuinfo").read_text(errors="replace").splitlines():
            if line.startswith("model name"):
                info["cpu_model"]=line.split(":",1)[1].strip(); break
    except OSError:
        pass
    try:
        for line in Path("/proc/meminfo").read_text(errors="replace").splitlines():
            if line.startswith("MemTotal:"):
                info["mem_total_kb"]=int(line.split()[1]); break
    except (OSError,ValueError,IndexError):
        pass
    return info

def run_one(feed,root,analyzer,mdjar,profiles=("auto",),host=None):
    fid=feed["feed_id"]
    work=root/fid.replace("/","_")
    shutil.rmtree(work,ignore_errors=True)
    (work/"analyzer").mkdir(parents=True)
    (work/"md").mkdir(parents=True)
    result={"feed":feed,"started_at_epoch":time.time()}
    if host: result["host"]=host
    z=work/"feed.zip"

    rc,err,download_meta=download(feed["url"],z)
    if rc!=0:
        result["download"]={"status":"failed","curl_exit":rc,"stderr":err,**download_meta}
        result["finished_at_epoch"]=time.time()
        shutil.rmtree(work,ignore_errors=True)
        return result
    b=z.stat().st_size
    sha=sha256_file(z)
    is_zip=zipfile.is_zipfile(z)
    result["download"]={"status":"ok" if is_zip else "not_zip",
                         "bytes":b,"sha256":sha,"is_zip":is_zip,**download_meta}
    if not is_zip:
        # This is a catalog URL/payload problem, not proof that the catalog
        # record is not a GTFS feed. Preserve enough evidence to adjudicate it.
        result["download"]["diagnostic"]=(
            "catalog URL returned a non-ZIP payload; this does not prove the "
            "catalog record is not a feed"
        )
        result["finished_at_epoch"]=time.time()
        shutil.rmtree(work,ignore_errors=True)
        return result

    stored=work/"stored-md.json"
    stored_url=((download_meta.get("effective_url") or "").rsplit("/",1)[0]+f"/report_{os.environ.get('MD_VERSION', '9.0.1')}.json") if download_meta.get("effective_url") else feed["stored_md_report_url"]
    src,se,stored_meta=download(stored_url,stored,max_time=45,max_size=20_000_000)
    if src==0:
        try:
            result["mobilitydata_stored"]=parse_md_report(stored)
            result["mobilitydata_stored"]["status"]="available"
            result["mobilitydata_stored"]["download"] = stored_meta
        except Exception as e:
            result["mobilitydata_stored"]={"status":"parse_error","error":repr(e)}
    else:
        result["mobilitydata_stored"]={"status":"unavailable","curl_exit":src,**stored_meta}

    profile_reports={profile:run_analyzer_profile(analyzer,z,work,profile) for profile in profiles}
    result["analyzer_profiles"]=profile_reports
    # Existing aggregate/consumer code compares this field with MobilityData.
    # Keep it as Auto when selected, while publishing every explicit profile in
    # the additive analyzer_profiles field.
    result["analyzer"]=profile_reports.get("auto") or next(iter(profile_reports.values()))

    mexit=run_timed(
      ["java","-Xmx12g","-jar",str(mdjar),"-i",str(z),"-o",str(work/"md"),"-d",MD_DATE],
      work/"md"/"time.txt",work/"md"/"stdout.txt",work/"md"/"stderr.txt",MD_TIMEOUT)
    mstderr=slurp(work/"md"/"stderr.txt")
    mr=work/"md"/"report.json"
    sysp=work/"md"/"system_errors.json"
    sys_errors=None
    if sysp.exists():
        try: sys_errors=json.loads(sysp.read_text())
        except Exception as e: sys_errors={"parse_error":repr(e)}
    m={"exit_code":mexit,"timing":timing(work/"md"/"time.txt"),"stderr_head":mstderr,"system_errors":sys_errors}
    if mr.exists():
        try:m.update(parse_md_report(mr))
        except Exception as e:m["parse_error"]=repr(e)
    m["state"]=classify_md(mexit,mr,sys_errors,mstderr)
    result["mobilitydata"]=m

    result["finished_at_epoch"]=time.time()
    shutil.rmtree(work,ignore_errors=True)
    return result

def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("--manifest",required=True)
    ap.add_argument("--shard",type=int,required=True)
    ap.add_argument("--shards",type=int,required=True)
    ap.add_argument("--analyzer",required=True)
    ap.add_argument("--md-jar",required=True)
    ap.add_argument("--out",required=True)
    ap.add_argument("--profiles",default="auto",help="comma-separated analyzer profiles: auto,v3,v4")
    args=ap.parse_args()
    try:
        profiles=parse_profiles(args.profiles)
    except ValueError as e:
        ap.error(str(e))
    manifest=json.loads(Path(args.manifest).read_text())
    feeds=[f for f in manifest["feeds"] if int(f["corpus_index"]) % args.shards == args.shard]
    root=Path(os.environ.get("RUNNER_TEMP","/tmp"))/f"gtfs-audit-{args.shard:03d}"
    root.mkdir(parents=True,exist_ok=True)
    analyzer=Path(args.analyzer).resolve(); mdjar=Path(args.md_jar).resolve()
    outp=Path(args.out); outp.parent.mkdir(parents=True,exist_ok=True)
    host=host_info()
    with outp.open("w",encoding="utf-8") as fh:
        for i,feed in enumerate(feeds,1):
            print(f"[shard {args.shard}/{args.shards}] {i}/{len(feeds)} {feed['feed_id']} {feed.get('provider','')}",flush=True)
            try:
                r=run_one(feed,root,analyzer,mdjar,profiles,host)
            except Exception as e:
                r={"feed":feed,"host":host,"runner_exception":repr(e),"finished_at_epoch":time.time()}
            fh.write(json.dumps(r,ensure_ascii=False,separators=(",",":"))+"\n")
            fh.flush()
    shutil.rmtree(root,ignore_errors=True)

if __name__=="__main__":
    main()
