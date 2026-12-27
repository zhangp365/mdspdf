"""Local PDF review regression runner. Never downloads copyrighted fixtures.

Requires the same markdown-it-py and Pillow used by the archived review reader.
Missing fixtures are an error, not a passing test. Run with an empty output path.
"""
from __future__ import annotations

import argparse
import hashlib
import html
import json
import re
import shutil
import subprocess
import time
from datetime import datetime, timezone
from html.parser import HTMLParser
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2), encoding='utf-8')

class VisibleHTML(HTMLParser):
    def __init__(self):
        super().__init__(); self.text=[]; self.images=[]
    def handle_data(self, text): self.text.append(text)
    def handle_starttag(self, tag, attrs):
        if tag=='img': self.images.append(dict(attrs).get('src',''))

def evidence(root, cases):
    results=[]
    for case in cases:
        folder=root/case['sample']
        output=json.loads((folder/'convert.stdout.json').read_text(encoding='utf-8'))
        lines=(folder/'converted.md').read_text(encoding='utf-8').splitlines()
        page=case['page']
        ranges=[p for p in output['index']['pages'] if p['page']==page]
        ranges=[r for p in ranges for r in p.get('ranges',[p])]
        excerpt='\n'.join('\n'.join(lines[r['start_line']-1:r['end_line']]) for r in ranges)
        item=dict(case, ranges=ranges, markdown=excerpt, status='requires_review',
            reader=f"reader.html?doc={case['sample']}&page={page}",
            images=[x for x in output.get('images',{}).get('items',[]) if x['page']==page])
        results.append(item)
    save(root/'case-evidence.json',results)
    return results

def verify_assets(root, manifest):
    audits=[]
    for source in manifest:
        folder=root/source['id']; parser=VisibleHTML()
        parser.feed((folder/'converted.html').read_text(encoding='utf-8'))
        refs=set(parser.images)
        files=set(p.relative_to(folder).as_posix() for p in (folder/'converted_assets').glob('*') if p.is_file())
        broken=[p for p in refs if not p.startswith(('http:','https:','data:')) and not (folder/html.unescape(p)).exists()]
        audits.append(dict(id=source['id'],assets=len(files),references=len(refs),unreferenced=sorted(files-refs),broken=broken))
    save(root/'asset-audit.json',audits)
    if any(x['broken'] for x in audits): raise RuntimeError('Broken local image references')
    return audits

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sources',type=Path,required=True)
    parser.add_argument('--out',type=Path,required=True)
    parser.add_argument('--exe',type=Path,default=REPO/'target/release/mdspdf.exe')
    parser.add_argument('--full',action='store_true',help='render and extract images before conversion')
    parser.add_argument('--verified-build',type=Path,help='optional source/binary proof from the checked build')
    args=parser.parse_args(); source_root=args.sources.resolve(); root=args.out.resolve()
    if root.exists() and any(root.iterdir()): raise RuntimeError('Use an empty output directory to avoid mixing versions')
    root.mkdir(parents=True,exist_ok=True); (root/'bin').mkdir()
    exe=root/'bin/mdspdf.exe'; shutil.copy2(args.exe.resolve(),exe)
    fixture=json.loads((REPO/'tests/pdf-review-cases.json').read_text(encoding='utf-8'))
    manifest=json.loads((source_root/'manifest.json').read_text(encoding='utf-8'))
    expected={s['id']:s for s in fixture['sources']}
    for source in manifest:
        path=source_root/source['id']/'source.pdf'
        if not path.is_file() or digest(path)!=expected[source['id']]['sha256']:
            raise RuntimeError(f"Missing or changed fixture: {source['id']}")
    save(root/'manifest.json',manifest)
    patch=subprocess.check_output(['git','-c','core.safecrlf=false','diff','--binary'],cwd=REPO,stderr=subprocess.DEVNULL)
    (root/'source-changes.patch').write_bytes(patch)
    source_files=sorted([*REPO.glob('crates/**/*.rs'),*REPO.glob('ports/opendataloader-rs/**/*.rs'),
        *REPO.glob('crates/**/Cargo.toml'),*REPO.glob('ports/**/Cargo.toml'),REPO/'Cargo.toml',REPO/'Cargo.lock',REPO/'rust-toolchain.toml'])
    tree={p.relative_to(REPO).as_posix():digest(p) for p in source_files if 'target' not in p.parts}
    save(root/'source-tree.json',tree)
    if args.verified_build:
        proof=json.loads(args.verified_build.read_text(encoding='utf-8'))
        if not proof.get('source_stable') or proof['source_tree_sha256']!=digest(root/'source-tree.json') or proof['binary_sha256']!=digest(exe):
            raise RuntimeError('The executable and current source do not match the verified build')
        save(root/'verified-build.json',proof)
    for name in tree:
        target=root/'source-snapshot'/name; target.parent.mkdir(parents=True,exist_ok=True)
        shutil.copy2(REPO/name,target)
    save(root/'environment.json',dict(timestamp=datetime.now(timezone.utc).isoformat(),
        git_head=subprocess.check_output(['git','rev-parse','HEAD'],cwd=REPO,text=True).strip(),
        binary_sha256=digest(exe),tracked_patch_sha256=hashlib.sha256(patch).hexdigest(),
        source_tree_sha256=digest(root/'source-tree.json'),
        version=subprocess.check_output([str(exe),'--version'],text=True).strip()))
    for source in manifest:
        folder=root/source['id']; folder.mkdir()
        for name in ('source.pdf','source.json','reference-text.txt'):
            shutil.copy2(source_root/source['id']/name,folder/name)
        if not args.full: shutil.copytree(source_root/source['id']/'pages',folder/'pages')
        commands=[]
        if args.full:
            commands=[('render',['render',folder/'source.pdf','--dpi','110','--format','jpg','-o',folder/'pages']),
                ('extract-images',['extract-images',folder/'source.pdf','-o',folder/'embedded-images'])]
        commands.append(('convert',['convert',folder/'source.pdf','-o',folder/'converted.md']))
        for label, command in commands:
            command=[str(exe),*map(str,command),'--json','--timeout-seconds','240']
            start=time.monotonic()
            run=subprocess.run(command,capture_output=True,timeout=300)
            (folder/f'{label}.stdout.json').write_bytes(run.stdout)
            (folder/f'{label}.stderr.txt').write_bytes(run.stderr)
            save(folder/f'{label}.run.json',dict(command=command,exit_code=run.returncode,seconds=time.monotonic()-start))
            print(source['id'],label,run.returncode,flush=True)
            if run.returncode: raise RuntimeError(f"{source['id']} {label} failed")
        output=json.loads((folder/'convert.stdout.json').read_text(encoding='utf-8'))
        if output.get('skipped_pages') or output.get('status')!='ok': raise RuntimeError(f"{source['id']} incomplete conversion")
    for name in ('analyze.py','reader.html'):
        shutil.copy2(source_root/name,root/name)
    subprocess.run(['python',str(root/'analyze.py')],check=True,stdout=(root/'analysis.log').open('w',encoding='utf-8'))
    evidence(root,fixture['cases']); verify_assets(root,manifest)
    if any(not (REPO/name).is_file() or digest(REPO/name)!=sha for name,sha in tree.items()):
        raise RuntimeError('Source changed during the regression run; do not use it as final evidence')
    links=''.join(f'<li><a href="reader.html?doc={c["sample"]}&page={c["page"]}">{c["case_id"]} · {html.escape(c["description"])}</a></li>' for c in fixture['cases'])
    (root/'index.html').write_text(f'<!doctype html><meta charset="utf-8"><title>PDF 回归复核</title><h1>27 个案例</h1><p>自动检查提供证据，图形完整性和阅读关系须逐页核对。</p><ol>{links}</ol>',encoding='utf-8')
    print(root,flush=True)

if __name__=='__main__': main()
