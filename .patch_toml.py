p = 'Cargo.toml'
s = open(p).read()
if 'toml =' not in s:
    s = s.replace('regex = "1"', 'regex = "1"' + chr(10) + 'toml = "0.9"')
open(p, 'w').write(s)
print('toml dep added')
