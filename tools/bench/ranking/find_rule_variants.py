#!/usr/bin/env python3
"""Score the candidate `supported` rules of step A on the development families and the 24-case set. Held-out families are never read.

    python3 tools/bench/ranking/find_rule_variants.py HARD.jsonl BASE-FEATURES.jsonl OLD-FEATURES.jsonl

The feature files are the `--features-out` of find_cases.py for the rule before step A (it carries the raw features of each case).
"""
import json
import sys

split=json.load(open('tools/bench/ranking/hard-split.json'))
dev=set(split['dev'])
def load(fx,ft):
    rows=[json.loads(l) for l in open(fx)]
    f=[json.loads(l) for l in open(ft)]
    return list(zip(rows,f))
F=1-1e-9
V={
 'V0 current': lambda x,s: True,
 'V1 coverage=1': lambda x,s: x['coverage']>=F,
 'V2 coverage=1, or coverage>=0.75 and margin>=0.75 (not single)': lambda x,s: x['coverage']>=F or (x['coverage']>=0.75 and x['candidates']>1 and x['margin']>=0.75),
 'V3 coverage>=0.75 (any margin)': lambda x,s: x['coverage']>=0.75,
 'V4 coverage=1, or coverage>=2/3 and margin>=0.75 (not single)': lambda x,s: x['coverage']>=F or (x['coverage']>=0.66 and x['candidates']>1 and x['margin']>=0.75),
}
def run(pairs,extra):
    r={}
    for n,fn in extra.items():
        err=cor=right=amb=ins=0
        for row,g in pairs:
            x=g['features']; ok=row['expected'] is not None and g['pick']==row['expected']
            right+=ok
            # base status
            st=g['status']
            if st=='supported' and not fn(x,False): st='ambiguous'
            err+= st=='supported' and not ok; cor+= st=='supported' and ok
            amb+= st=='ambiguous'; ins+= st=='insufficient_evidence'
        r[n]=(err,cor,right,amb,ins)
    return r
hard=[p for p in load(sys.argv[1], sys.argv[2]) if p[0]['site'] in dev]
old=load('tools/bench/ranking/held-out.jsonl', sys.argv[3])
for label,pairs in (('dev',hard),('old24',old)):
    print(label,len(pairs))
    for n,(err,cor,right,amb,ins) in run(pairs,V).items():
        print(f'  {n}: errors {err} correct {cor} recall {cor/right:.1%} ambiguous {amb} insuff {ins}')
