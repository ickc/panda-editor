. scripts/libpandoc.sh
PANDA_SITE=$(cygpath -m "$PWD/target/release/panda-site.exe"); export PANDA_SITE
run() { cargo test -q --release --locked -p panda-server --features site-view --test site -- --nocapture $1; }
dump() {
  pwsh -NoProfile -Command '
    $all = Get-CimInstance Win32_Process
    $all | Where-Object { $_.Name -match "^(sh|bash|cat|sleep|panda|site|env|conhost|git)" } |
      Sort-Object CreationDate |
      ForEach-Object { "{0} <- {1} {2:HH:mm:ss} {3} | {4}" -f $_.ProcessId, $_.ParentProcessId, $_.CreationDate, $_.Name, $_.CommandLine }
    Get-Process | Where-Object { $_.Name -match "^(sh|bash|cat|sleep|panda-site)$" } |
      ForEach-Object { "{0} {1} cpu {2}: {3}" -f $_.Id, $_.Name, $_.CPU, (($_.Threads | ForEach-Object { "$($_.ThreadState)/$($_.WaitReason)" }) -join " ") }'
}
end=$((SECONDS + 1500)); n=0; hung=0
while [ $SECONDS -lt $end ] && [ $hung -lt 4 ]; do
  # the test alone, then the whole file
  case $((n % 2)) in 0) what=a_stuck_filter_is_stopped late=36;; 1) what= late=66;; esac
  run $what > out.txt 2>&1 & pid=$!
  t=$SECONDS; said=
  while kill -0 $pid 2>/dev/null; do
    sleep 1
    if [ -z "$said" ] && [ $((SECONDS - t)) -gt $late ]; then said=1; date +%T; echo "LATE [$what]"; dump; fi
  done
  wait $pid; s=$?
  echo "RUN $n [$what] status $s in $((SECONDS - t)) s: $(grep -o 'the page after: [^;]*' out.txt)"
  if [ $s -ne 0 ]; then hung=$((hung + 1)); grep -A12 'the page after' out.txt; grep -A3 'panicked at' out.txt; fi
  n=$((n + 1))
done
