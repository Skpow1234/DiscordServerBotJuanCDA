# Python slim + FFmpeg + Opus (voz) para música
FROM python:3.12-slim

# Evita prompts
ENV DEBIAN_FRONTEND=noninteractive

# Paquetes del sistema: ffmpeg y libopus para voz
RUN apt-get update && \
    apt-get install -y --no-install-recommends ffmpeg libopus0 && \
    rm -rf /var/lib/apt/lists/*

# Carpeta de la app
WORKDIR /app
COPY requirements.txt /app/
RUN pip install --no-cache-dir -r requirements.txt

# Copia el código
COPY . /app

# Directorio para datos persistentes (Render Disk)
RUN mkdir -p /data
ENV DB_PATH=/data/guild_data.sqlite3

# Comando de arranque
CMD ["python", "bot.py"]
