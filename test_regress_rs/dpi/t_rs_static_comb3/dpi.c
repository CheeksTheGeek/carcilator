extern int set_v(int);
int poke(int x) { return set_v(x % 5); }
