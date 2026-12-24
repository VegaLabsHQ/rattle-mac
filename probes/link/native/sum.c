// A function of C that takes a structure by its value.

struct point {
    double x, y;
};

double sum_of(struct point point, double factor) { return (point.x + point.y) * factor; }
