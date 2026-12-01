"""Write a large, realistic C file for `feather --bench`.

Usage: python3 tools/gen-bench-file.py OUT.c [LINES]   (default 100000 lines)
"""
import sys

out = sys.argv[1]
target = int(sys.argv[2]) if len(sys.argv) > 2 else 100_000

FUNC = """/*
** ft_function_{i}: sums the values of a list, skipping negative ones.
*/
static int\tft_function_{i}(t_list *list, int limit)
{{
\tint\t\ttotal;
\tt_list\t*node;

\ttotal = 0;
\tnode = list;
\twhile (node && total < limit)
\t{{
\t\tif (node->value >= 0)
\t\t\ttotal += node->value * {i} % 7;
\t\tnode = node->next;
\t}}
\treturn (total);
}}

"""

header = '#include <stdlib.h>\n#include "libft.h"\n\n'
lines = header.count("\n")
with open(out, "w") as f:
    f.write(header)
    i = 0
    while lines < target:
        block = FUNC.format(i=i)
        f.write(block)
        lines += block.count("\n")
        i += 1
print(f"{out}: {lines} lines")
