# The browser version of a wimp application, served by nginx on port 8080
# as an unprivileged user. The build context holds this file,
# nginx.conf.template and site/ (what scripts/web.sh built).
FROM docker.io/nginxinc/nginx-unprivileged:stable-alpine
ENV CONNECT_SRC=""
COPY nginx.conf.template /etc/nginx/templates/default.conf.template
COPY site/ /usr/share/nginx/html/
