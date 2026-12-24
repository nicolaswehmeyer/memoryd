# How the planner assigns berths

The planner treats berths as intervals on a line and vessels as blocks with a length, a draught and a time window. It first places vessels that fit only one berth, then the rest by arrival time, and finally tries to swap pairs for up to two seconds.

Exact solvers were tried. They found plans about three percent better but needed minutes on busy days.
