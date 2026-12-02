cmd /C ping -n 2 127.0.0.1 &
jobs
echo "--- wait ---"
wait
jobs
echo "[end]"
