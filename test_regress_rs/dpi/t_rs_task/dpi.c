int divmod(int a, int b, int* q, int* r, int* calls) {
  *q = a / b; *r = a % b; *calls += 1;
  return 0;
}
